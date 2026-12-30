//! The panel: downloading the project, opening the one that is there, and updating the runtime.

use crate::app::App;
use crate::jobs::{Job, finished};
use egui::{RichText, TextEdit};
use hmi_core::Project;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the window is open for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Task {
    #[default]
    Download,
    Open,
    Update,
}

#[derive(Default)]
pub struct Device {
    pub open: bool,
    pub task: Task,
    pub pin: String,
    /// What the panel last said about itself.
    info: Option<Value>,
    check: Option<Job<Result<Value, String>>>,
    download: Option<Job<Result<(), String>>>,
    upload: Option<Job<Result<Project, String>>>,
    update: Option<Job<Result<String, String>>>,
    /// The runtime to send.
    pub file: Option<PathBuf>,
    /// The download or the update waits for a yes.
    asking: bool,
    message: Option<Result<String, String>>,
}

impl Device {
    pub fn start(&mut self, task: Task) {
        self.open = true;
        if self.task != task {
            (self.task, self.message, self.asking) = (task, None, false);
        }
    }

    fn busy(&self) -> bool {
        self.check.is_some() || self.download.is_some() || self.upload.is_some() || self.update.is_some()
    }
}

/// `http://host:port` for what was typed: a name or address, with or without a port.
fn base(address: &str) -> Result<String, String> {
    let a = address.trim().trim_start_matches("http://").trim_end_matches('/');
    let ok = !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c));
    if !ok {
        return Err("Enter the panel's address, such as 192.168.1.50 or raspberrypi.local.".into());
    }
    let a = if a.matches(':').count() > 1 && !a.contains('[') { format!("[{a}]") } else { a.to_string() };
    let port = a.rsplit_once(':').is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    Ok(if port { format!("http://{a}") } else { format!("http://{a}:8080") })
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(seconds)))
        .timeout_connect(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .build()
        .into()
}

pub fn read_info(base: &str) -> Result<Value, String> {
    let mut r = agent(8).get(format!("{base}/device.json")).call().map_err(|e| format!("No answer from {base}: {e}"))?;
    let v: Value = r.body_mut().read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if v["product"] != "RhubarbHMI" { Err(format!("{base} is not a RhubarbHMI runtime.")) } else { Ok(v) }
}

pub fn send(base: &str, pin: &str, project: &str) -> Result<(), String> {
    let project: Value = serde_json::from_str(project).map_err(|e| e.to_string())?;
    let body = json!({ "pin": pin, "project": project }).to_string();
    let r = agent(60).post(format!("{base}/download")).header("X-RhubarbHMI", "1").content_type("application/json").send(body);
    let text = r.map_err(|e| format!("The download failed: {e}"))?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v["error"].is_null() && v.is_object() => Ok(()),
        Ok(Value::Object(v)) => Err(v["error"].as_str().unwrap_or("The panel refused the project.").into()),
        _ => Err(format!("The panel answered: {}", text.chars().take(200).collect::<String>())),
    }
}

const TOO_OLD: &str = "The runtime on the panel is too old for this. Install the current version there once, with its installer.";

/// The project that is on the panel, which may have problems.
pub fn fetch(base: &str, pin: &str) -> Result<Project, String> {
    let r = agent(60).post(format!("{base}/upload")).header("X-RhubarbHMI", "1").header("X-RhubarbHMI-PIN", pin).send_empty();
    let mut r = r.map_err(|e| format!("No answer from {base}: {e}"))?;
    if r.status() == 404 {
        return Err(TOO_OLD.into());
    }
    let text = r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|_| "The panel's answer can't be read.".to_string())?;
    match v["error"].as_str() {
        Some(e) => Err(e.into()),
        None => Project::unchecked(&v["project"].to_string()),
    }
}

/// Sends a runtime and waits until it runs. Returns its version.
pub fn update(base: &str, pin: &str, file: &Path) -> Result<String, String> {
    let program = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let before = read_info(base)?;
    if before["updates"].is_null() {
        return Err(TOO_OLD.into());
    }
    let r = agent(300).post(format!("{base}/update")).header("X-RhubarbHMI", "1").header("X-RhubarbHMI-PIN", pin);
    let text = r.content_type("application/octet-stream").send(&program[..]);
    let text = text.map_err(|e| format!("The update failed: {e}"))?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    let version = match (v["version"].as_str(), v["error"].as_str()) {
        (Some(version), _) => version.to_string(),
        (_, Some(e)) => return Err(e.into()),
        _ => return Err(format!("The panel answered: {}", text.chars().take(200).collect::<String>())),
    };
    // It releases buttons and lets scripts finish before it starts again.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(500));
        if let Ok(now) = read_info(base).map(|i| (i["started"] != before["started"], i["version"].as_str().unwrap_or("?").to_string()))
            && now.0
        {
            return if now.1 == version { Ok(version) } else { Err(format!("The panel went on with version {}: see the messages there.", now.1)) };
        }
    }
    Err("The update was sent, but the runtime did not come back within 90 seconds.".into())
}

pub fn show(ctx: &egui::Context, app: &mut App) {
    let mut d = std::mem::take(&mut app.device);
    let mut opened = None;
    if let Some(r) = finished(&mut d.check) {
        match r.and_then(|r| r) {
            Ok(v) => d.info = Some(v),
            Err(e) => (d.info, d.message, d.asking) = (None, Some(Err(e)), false),
        }
    }
    let mut again = false;
    if let Some(r) = finished(&mut d.download) {
        d.message = Some(r.and_then(|r| r).map(|()| "Downloaded. The panel runs this project.".into()));
        again = true;
    }
    if let Some(r) = finished(&mut d.update) {
        d.message = Some(r.and_then(|r| r).map(|v| format!("Updated. The panel runs version {v}.")));
        again = true;
    }
    if let Some(r) = finished(&mut d.upload) {
        match r.and_then(|r| r) {
            Ok(p) => opened = Some(p),
            Err(e) => d.message = Some(Err(e)),
        }
    }
    if again && let Ok(b) = base(&app.settings.panel) {
        d.check = Some(Job::thread(ctx, move || read_info(&b)));
    }
    let title = match d.task {
        Task::Download => "Download to panel",
        Task::Open => "Open project from panel",
        Task::Update => "Update the panel's runtime",
    };
    let mut open = d.open;
    let window = egui::Window::new(title).id(egui::Id::unique("panel_window")).open(&mut open);
    window.default_pos([420.0, 120.0]).default_width(380.0).resizable(false).collapsible(false).show(ctx, |ui| {
        panel(ui, app, &mut d);
    });
    d.open = open;
    if !open {
        // It would open a project long after somebody gave up
        d.upload = None;
    }
    if d.asking && d.check.is_none() && d.info.is_some() {
        ask(ctx, app, &mut d);
    }
    app.device = d;
    if let Some(p) = opened {
        app.open_from_panel(ctx, p);
    }
}

fn panel(ui: &mut egui::Ui, app: &mut App, d: &mut Device) {
    let ctx = ui.ctx().clone();
    let busy = d.busy();
    egui::Grid::new("device").num_columns(2).show(ui, |ui| {
        ui.label("Panel address");
        let r = ui.add_enabled(!busy, TextEdit::singleline(&mut app.settings.panel).hint_text("192.168.1.50").desired_width(200.0));
        if r.changed() {
            (d.info, d.message) = (None, None);
        }
        if r.lost_focus() {
            app.settings.save(&app.data);
        }
        ui.end_row();
        ui.label("PIN").on_hover_text("The one set on the panel with: sudo rhubarbhmi pin. Not needed for this computer.");
        ui.add(TextEdit::singleline(&mut d.pin).password(true).desired_width(100.0));
        ui.end_row();
        if d.task == Task::Update {
            ui.label("Runtime file");
            ui.horizontal(|ui| {
                if ui.button("Choose…").clicked()
                    && let Some(f) = rfd::FileDialog::new().add_filter("RhubarbHMI runtime", &["bin"]).add_filter("All files", &["*"]).pick_file()
                {
                    (d.file, d.message) = (Some(f), None);
                }
                if let Some(f) = &d.file {
                    ui.label(f.file_name().unwrap_or_default().to_string_lossy());
                }
            });
            ui.end_row();
        }
    });
    match d.task {
        Task::Update => ui.weak("rhubarbhmi-runtime-….bin from the release: pi-64bit, pi-32bit or pc. The kiosk's own files only change with the installer."),
        _ => ui.weak("The PIN and the project travel unencrypted: use a network you trust."),
    };
    let problems = app.problems.len();
    let (name, hint) = match d.task {
        Task::Download => ("Download", (problems > 0).then_some("Fix the project's problems first")),
        Task::Open => ("Open project", None),
        Task::Update => ("Update runtime", d.file.is_none().then_some("Choose the file first")),
    };
    ui.horizontal(|ui| {
        let check = ui.add_enabled(!busy, egui::Button::new("Check"));
        let go = ui.add_enabled(!busy && hint.is_none(), egui::Button::new(name));
        let go = go.on_disabled_hover_text(hint.unwrap_or("Busy"));
        if check.clicked() || go.clicked() {
            d.message = None;
            match base(&app.settings.panel) {
                Ok(b) if go.clicked() && d.task == Task::Open => {
                    let pin = d.pin.clone();
                    d.upload = Some(Job::thread(&ctx, move || fetch(&b, &pin)));
                }
                Ok(b) => {
                    d.asking = go.clicked();
                    d.info = None;
                    d.check = Some(Job::thread(&ctx, move || read_info(&b)));
                }
                Err(e) => d.message = Some(Err(e)),
            }
        }
        if busy {
            ui.spinner();
        }
        if d.update.is_some() {
            ui.label("Sending, then the runtime starts again…");
        }
    });
    if let Some(i) = &d.info {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Runs:");
            ui.strong(i["project"].as_str().unwrap_or_default());
            if i["id"] == app.project.id().as_str() {
                ui.label(RichText::new("same as this project").color(egui::Color32::from_rgb(40, 160, 70)));
            }
        });
        let processor = i["processor"].as_str().map(|p| format!(" for {p}")).unwrap_or_default();
        ui.label(format!("Runtime version {}{processor}", i["version"].as_str().unwrap_or("?")));
        for (name, up) in i["links"].as_object().into_iter().flatten() {
            ui.label(format!("{name}: {}", if *up == true { "connected" } else { "not connected" }));
        }
        if let Some(p) = i["scripts"].as_str().filter(|_| !app.project.scripts.is_empty()) {
            ui.colored_label(ui.visuals().warn_fg_color, p);
        }
        if i["downloads"] == false {
            ui.label("It was started with a fixed project and takes no downloads.");
        }
    }
    match &d.message {
        Some(Ok(m)) => drop(ui.label(m)),
        Some(Err(e)) => drop(ui.colored_label(ui.visuals().error_fg_color, e)),
        None => {}
    }
}

fn ask(ctx: &egui::Context, app: &App, d: &mut Device) {
    let info = d.info.clone().unwrap_or_default();
    let text = |k: &str| info[k].as_str().unwrap_or_default().to_string();
    let updating = d.task == Task::Update;
    egui::Modal::new(egui::Id::unique("ask_download")).show(ctx, |ui| {
        ui.set_max_width(400.0);
        if updating {
            ui.heading("Update the runtime?");
            let file = d.file.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
            ui.label(format!("{file} replaces version {} on {}.", text("version"), app.settings.panel));
            ui.label("The HMI stops for some seconds, on every screen. Buttons that are down are released. The project and the PIN stay.");
        } else {
            ui.heading("Download?");
            ui.label(format!("\"{}\" replaces \"{}\" on {}.", app.project.name, text("project"), app.settings.panel));
            ui.label("The screens there change at once. Buttons that are down are released.");
            if !app.project.scripts.is_empty() {
                ui.label("Its Python scripts run on the panel.");
            }
        }
        ui.horizontal(|ui| {
            if ui.button(if updating { "Update it" } else { "Replace it" }).clicked() {
                d.asking = false;
                if let Ok(b) = base(&app.settings.panel) {
                    let pin = d.pin.clone();
                    match d.file.clone().filter(|_| updating) {
                        Some(f) => d.update = Some(Job::thread(ctx, move || update(&b, &pin, &f))),
                        None => {
                            let project = app.project.to_json();
                            d.download = Some(Job::thread(ctx, move || send(&b, &pin, &project)));
                        }
                    }
                }
            }
            if ui.button("Cancel").clicked() {
                d.asking = false;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::base;

    #[test]
    fn addresses() {
        for (typed, want) in [
            (" 10.0.0.9 ", "http://10.0.0.9:8080"),
            ("http://pi.local/", "http://pi.local:8080"),
            ("pi:81", "http://pi:81"),
            ("fe80::1", "http://[fe80::1]:8080"),
            ("[fe80::1]:81", "http://[fe80::1]:81"),
        ] {
            assert_eq!(base(typed).unwrap(), want);
        }
        for bad in ["", "a b", "x/y", "a@b"] {
            assert!(base(bad).is_err());
        }
    }
}
