//! The preview: the real runtime, on this computer only, shown in the web browser.

use hmi_core::Project;
use hmi_runtime::{Server, Settings, Values};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub struct Preview {
    server: Arc<Server>,
    stop: CancellationToken,
    task: JoinHandle<()>,
    pub url: String,
    pub values: Values,
}

impl Preview {
    pub fn start(rt: &Runtime, project: Project, values: Values, passwords: BTreeMap<String, String>, data: PathBuf) -> Result<Preview, String> {
        let _in = rt.enter();
        let listen = || {
            let l = std::net::TcpListener::bind("127.0.0.1:0")?;
            l.set_nonblocking(true)?;
            let port = l.local_addr()?.port();
            std::io::Result::Ok((tokio::net::TcpListener::from_std(l)?, port))
        };
        let (listener, port) = listen().map_err(|e| format!("cannot start the preview: {e}"))?;
        let settings = Settings { data, pin: None, passwords, downloads: false, preview: true, python: Some(hmi_runtime::scripts::PYTHON.into()) };
        let server = Server::start(settings, project, values).map_err(|e| format!("{e:#}"))?;
        let stop = CancellationToken::new();
        let (s, t) = (server.clone(), stop.clone());
        let task = rt.spawn(async move { drop(s.serve(listener, t).await) });
        Ok(Preview { server, stop, task, url: format!("http://127.0.0.1:{port}/"), values })
    }

    /// Shows the project as it is now; open pages follow.
    pub fn update(&mut self, rt: &Runtime, project: Project, values: Values, passwords: BTreeMap<String, String>) {
        self.values = values;
        self.server.set_passwords(passwords);
        let server = self.server.clone();
        rt.spawn(async move { drop(server.replace(project, values).await) });
    }

    /// Whether a browser shows it.
    pub fn watched(&self) -> bool {
        self.server.browsers() > 0
    }

    pub fn output(&self) -> Vec<String> {
        self.server.script_output()
    }

    pub fn stop(self) {
        self.stop.cancel();
    }

    /// Stops and waits until buttons that are down were released.
    pub fn finish(self, rt: &Runtime) {
        self.stop.cancel();
        let _ = rt.block_on(async { tokio::time::timeout(Duration::from_secs(6), self.task).await });
    }
}
