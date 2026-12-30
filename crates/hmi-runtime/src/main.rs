//! RhubarbHMI runtime: shows a project's screens in web browsers, on the panel and on
//! other computers, and exchanges their tags with PLCs over OPC UA.

use anyhow::{Context, bail};
use clap::Parser;
use hmi_core::Project;
use hmi_runtime::access::{self, Secrets};
use hmi_runtime::{Server, Settings, Values, messages, scripts, server, update};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(name = "rhubarbhmi-runtime", version, about = "RhubarbHMI runtime: a project's screens as web pages, with OPC UA")]
struct Args {
    /// Run this project (.hmiproj) and take no downloads. Without it, the runtime runs
    /// the project downloaded last from RhubarbHMI Studio
    project: Option<PathBuf>,
    /// Address to listen on; 127.0.0.1 for this computer only
    #[arg(long, default_value = "0.0.0.0")]
    bind: IpAddr,
    #[arg(long, default_value_t = 8080)]
    port: u16,
    /// Folder for the downloaded project, the PIN, passwords and certificates [default: ~/.local/share/rhubarbhmi]
    #[arg(long, env = "RHUBARBHMI_DATA")]
    data: Option<PathBuf>,
    /// The Python program for the project's scripts, such as that of a virtual environment
    #[arg(long, default_value = scripts::PYTHON)]
    python: PathBuf,
    /// Don't run scripts: without them, a downloaded project can do nothing but show screens
    /// and exchange tags
    #[arg(long, conflicts_with = "python")]
    no_scripts: bool,
    /// Only check the project
    #[arg(long)]
    check: bool,
    /// Set the PIN other computers need to operate (asked for; empty to remove it)
    #[arg(long, conflicts_with = "check")]
    set_pin: bool,
    /// Set the OPC UA password of a connection (asked for; empty to remove it)
    #[arg(long, value_name = "CONNECTION", conflicts_with_all = ["check", "set_pin"])]
    set_password: Option<String>,
}

fn main() -> anyhow::Result<()> {
    // The OPC UA library warns about the same settings at each connection.
    let filter = "warn,opcua_client::config=error,opcua_crypto::certificate_store=error,hmi_runtime=info,rhubarbhmi_runtime=info";
    let mut log = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(filter));
    if std::env::var_os("JOURNAL_STREAM").is_some() {
        // As a service: the journal has the time.
        log.format_timestamp(None);
    }
    messages::keep(log.build());
    let args = Args::parse();
    let data = match args.data {
        Some(d) => d,
        None => Path::new(&std::env::var_os("HOME").context("HOME is not set: give --data")?).join(".local/share/rhubarbhmi"),
    };
    let secrets_path = data.join("secrets.toml");

    if args.set_pin {
        let mut s = open_secrets(&data, &secrets_path)?;
        let pin = ask("New PIN (4 to 12 digits, empty to remove): ")?;
        if !pin.is_empty() {
            access::check_pin(&pin)?;
        }
        s.pin = Some(pin).filter(|p| !p.is_empty());
        s.save(&secrets_path)?;
        println!("{} The runtime uses it from its next start.", if s.pin.is_some() { "PIN set." } else { "PIN removed." });
        return Ok(());
    }

    if args.project.is_none() && !args.check && args.set_password.is_none() {
        update::start_newest(&data);
    }

    let load = |path: &Path| Project::load(path).map_err(|e| anyhow::anyhow!("{}:\n{e}", path.display()));
    let stored = server::stored_project(&data);
    let project = match &args.project {
        Some(path) => load(path)?,
        None if stored.exists() => match load(&stored) {
            Ok(p) => p,
            Err(e) if args.check || args.set_password.is_some() => return Err(e),
            // Not the end: only a runtime that runs can take a new download.
            Err(e) => {
                log::error!("{e:#}");
                server::no_project("The stored project can't be used.")
            }
        },
        None if args.check || args.set_password.is_some() => bail!("no project was downloaded yet: give one"),
        None => server::no_project("No project yet."),
    };
    if args.check {
        println!("{}: OK ({} screens, {} tags)", project.name, project.screens.len(), project.tags.len());
        return Ok(());
    }
    if let Some(name) = args.set_password {
        if !project.connections.iter().any(|c| c.name == name) {
            bail!("the project has no connection '{name}'");
        }
        let mut s = open_secrets(&data, &secrets_path)?;
        match ask(&format!("Password for {name} (empty to remove): "))? {
            p if p.is_empty() => s.passwords.remove(&name),
            p => s.passwords.insert(name, p),
        };
        s.save(&secrets_path)?;
        println!("Saved. The runtime uses it from its next start.");
        return Ok(());
    }

    let secrets = open_secrets(&data, &secrets_path)?;
    let runtime = tokio::runtime::Runtime::new()?;
    let settings = Settings {
        data,
        pin: secrets.pin,
        passwords: secrets.passwords,
        downloads: args.project.is_none(),
        python: (!args.no_scripts).then_some(args.python),
        preview: false,
    };
    let result = runtime.block_on(run(project, settings, SocketAddr::new(args.bind, args.port)));
    runtime.shutdown_timeout(Duration::from_secs(1));
    if result? {
        return Err(update::restart()).context("cannot start the update");
    }
    Ok(())
}

fn open_secrets(data: &Path, path: &Path) -> anyhow::Result<Secrets> {
    std::fs::create_dir_all(data).with_context(|| format!("cannot create {}", data.display()))?;
    Secrets::load(path)
}

fn ask(question: &str) -> anyhow::Result<String> {
    eprint!("{question}");
    let mut s = String::new();
    if std::io::stdin().read_line(&mut s)? == 0 {
        bail!("nothing was typed");
    }
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

/// Whether it ended for an update.
async fn run(project: Project, settings: Settings, addr: SocketAddr) -> anyhow::Result<bool> {
    let listener =
        tokio::net::TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))?;
    log::info!("{}: http://localhost:{}/", project.name, addr.port());
    if settings.pin.is_none() && !addr.ip().is_loopback() {
        log::info!("other computers can only watch: no PIN is set (sudo rhubarbhmi pin, or --set-pin)");
    }
    let server = Server::start(settings, project, Values::Plc)?;
    let stop = CancellationToken::new();
    let stopped = stop.clone();
    tokio::spawn(async move {
        stop_signal().await;
        log::info!("stopping");
        stopped.cancel();
    });
    server.clone().serve(listener, stop).await?;
    Ok(server.updated())
}

async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
