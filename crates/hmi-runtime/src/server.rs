//! Runs one project after the other: each download replaces the last.

use crate::access::Access;
use crate::link::{Kept, Link, Writer};
use crate::scripts::{self, Scripts};
use crate::store::Store;
use crate::web::{self, App};
use anyhow::Context;
use hmi_core::{Kind, Object, Panel, Project, Screen, Text};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// Where the tags' values come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Values {
    Plc,
    /// Made up, without any PLC.
    Simulated,
}

pub struct Settings {
    /// Folder for certificates and the downloaded project.
    pub data: PathBuf,
    pub pin: Option<String>,
    /// OPC UA passwords by connection.
    pub passwords: BTreeMap<String, String>,
    /// Whether the IDE may replace the project.
    pub downloads: bool,
    /// The Python program for scripts; `None`: scripts don't run.
    pub python: Option<PathBuf>,
    /// Say on the page that it is a preview.
    pub preview: bool,
}

pub struct Server {
    settings: Settings,
    passwords: RwLock<BTreeMap<String, String>>,
    access: Arc<Access>,
    app: RwLock<Arc<App>>,
    /// Held while the project is replaced.
    links: Mutex<Links>,
    /// How many pages of the panel's own browser are drawing; a kiosk whose browser died or
    /// froze has none.
    pub(crate) panels: Arc<AtomicUsize>,
}

struct Links {
    stop: CancellationToken,
    /// Each ends with its server's URL and the release writes it still holds.
    tasks: JoinSet<(String, Vec<Kept>)>,
}

/// The project downloaded last.
pub fn stored_project(data: &Path) -> PathBuf {
    data.join("project.hmiproj")
}

/// Shown until the first download, or when the downloaded project can't be used.
pub fn no_project(why: &str) -> Project {
    let text = Text {
        text: format!("{why}\nDownload one from RhubarbHMI Studio."),
        color: "#ffffff".into(),
        font_size: 36.0,
        align: hmi_core::Align::Center,
        ..Default::default()
    };
    let object = Object { name: "Text".into(), x: 0.0, y: 0.0, width: 1280.0, height: 720.0, animations: Default::default(), kind: Kind::Text(text) };
    Project {
        connections: Vec::new(),
        panel: Panel::default(),
        start_screen: "Screen".into(),
        screens: vec![Screen { name: "Screen".into(), background: "#1f2933".into(), objects: vec![object], on_open: vec![] }],
        ..Project::new("No project")
    }
}

impl Server {
    /// Starts a project. Must be called in a tokio runtime.
    pub fn start(settings: Settings, project: Project, values: Values) -> anyhow::Result<Arc<Server>> {
        let access = Arc::new(Access::new(settings.pin.clone()));
        let (app, links) = run(&settings, &settings.passwords, &access, project, values, Vec::new())?;
        let passwords = RwLock::new(settings.passwords.clone());
        Ok(Arc::new(Server { settings, passwords, access, app: RwLock::new(app), links: Mutex::new(links), panels: Arc::default() }))
    }

    /// Answers browsers until `stop`, then stops the project.
    pub async fn serve(self: Arc<Self>, listener: tokio::net::TcpListener, stop: CancellationToken) -> anyhow::Result<()> {
        let service = web::router(self.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let result = tokio::select! {
            r = async { axum::serve(listener, service).await } => r.context("the web server failed"),
            _ = stop.cancelled() => Ok(()),
        };
        self.stop_project(&mut *self.links.lock().await).await;
        result
    }

    /// Replaces the running project; open pages load the new one.
    pub async fn replace(&self, project: Project, values: Values) -> anyhow::Result<()> {
        let mut links = self.links.lock().await;
        let kept = self.stop_project(&mut links).await;
        let passwords = self.passwords.read().unwrap().clone();
        let (app, new) = run(&self.settings, &passwords, &self.access, project, values, kept)?;
        *self.app.write().unwrap() = app;
        *links = new;
        Ok(())
    }

    /// How many browsers show the project now.
    pub fn browsers(&self) -> usize {
        web::MAX_BROWSERS - self.app().browsers.available_permits()
    }

    /// What scripts printed, and their errors: the last lines.
    pub fn script_output(&self) -> Vec<String> {
        self.app().scripts.output()
    }

    /// The OPC UA passwords from the next [`Server::replace`] on.
    pub fn set_passwords(&self, passwords: BTreeMap<String, String>) {
        *self.passwords.write().unwrap() = passwords;
    }

    /// Releases the buttons that are down, runs the scripts that wait, then ends the links.
    async fn stop_project(&self, links: &mut Links) -> Vec<(String, Vec<Kept>)> {
        let app = self.app();
        app.stop.cancel();
        let all = app.browsers.acquire_many(web::MAX_BROWSERS as u32);
        let _ = tokio::time::timeout(Duration::from_secs(4), all).await;
        app.scripts.finish().await;
        links.stop.cancel();
        let mut kept = Vec::new();
        let ended = async {
            while let Some(r) = links.tasks.join_next().await {
                kept.extend(r.ok());
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(8), ended).await;
        kept
    }

    pub(crate) fn app(&self) -> Arc<App> {
        self.app.read().unwrap().clone()
    }

    /// What the IDE shows about this runtime.
    pub(crate) fn info(&self) -> Value {
        let app = self.app();
        json!({
            "product": "RhubarbHMI", "version": env!("CARGO_PKG_VERSION"),
            "project": app.project.name, "id": app.id, "links": app.store.links(),
            "downloads": self.settings.downloads, "pin": self.access.has_pin(),
            "scripts": app.scripts.problem(),
            "panel": self.panels.load(Ordering::Relaxed) > 0,
        })
    }

    pub(crate) async fn download(&self, project: &str, pin: &str, panel: bool) -> Result<(), String> {
        if !self.settings.downloads {
            return Err("This runtime was started with a fixed project. Start it without one to download.".into());
        }
        if !panel {
            if !self.access.has_pin() {
                return Err("No PIN is set on the panel. Set one there first: sudo rhubarbhmi pin".into());
            }
            let login = self.access.login(pin)?;
            self.access.logout(&login);
        }
        let project = Project::from_json(project)?;
        project.save(&stored_project(&self.settings.data))?;
        log::info!("{}: downloaded", project.name);
        self.replace(project, Values::Plc).await.map_err(|e| format!("{e:#}"))
    }
}

fn run(
    settings: &Settings,
    passwords: &BTreeMap<String, String>,
    access: &Arc<Access>,
    project: Project,
    values: Values,
    mut kept: Vec<(String, Vec<Kept>)>,
) -> anyhow::Result<(Arc<App>, Links)> {
    let names = project.connections.iter().map(|c| c.name.clone());
    let store = Arc::new(Store::new(project.tags.iter().map(|t| t.name.clone()), names));
    let stop = CancellationToken::new();
    let mut tasks = JoinSet::new();
    let mut writers: Vec<Writer> = Vec::new();
    for (i, c) in project.connections.iter().enumerate() {
        if values == Values::Simulated {
            let (sim, writer) = crate::sim::new(i, c, &project, store.clone(), stop.clone());
            tasks.spawn(async move {
                sim.await;
                (String::new(), Vec::new())
            });
            writers.push(writer);
            continue;
        }
        // Each its own folder: they would make their certificates at the same time.
        let pki = settings.data.join("pki").join(i.to_string());
        let password = passwords.get(&c.name).cloned();
        // A button released during the change is still released in the PLC.
        let held = kept.iter().position(|(url, _)| *url == c.url).map(|k| kept.swap_remove(k).1).unwrap_or_default();
        let (link, writer) = Link::new(i, c, password, &project.tags, pki, store.clone(), stop.clone(), held)?;
        let url = c.url.clone();
        tasks.spawn(async move { (url, link.run().await) });
        writers.push(writer);
    }
    for (url, k) in kept.iter().filter(|(_, k)| !k.is_empty()) {
        log::warn!("{} button releases for {url} were not written: the new project doesn't use it", k.len());
    }
    let by_tag = project
        .tags
        .iter()
        .filter_map(|t| project.connections.iter().position(|c| c.name == t.connection))
        .map(|i| writers[i].clone())
        .collect();
    let note = settings.preview.then_some(match values {
        Values::Plc => "Preview: connected to the PLC",
        Values::Simulated => "Preview: simulated values",
    });
    let (scripts, queue) = Scripts::new();
    let app = Arc::new(App::new(project, store, by_tag, access.clone(), note, scripts));
    tokio::spawn(crate::alarms::run(app.clone()));
    tokio::spawn(crate::history::run(app.clone()));
    scripts::run(app.clone(), queue, settings.python.clone(), settings.data.join("files"));
    Ok((app, Links { stop, tasks }))
}
