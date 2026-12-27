//! Downloading the project to a panel.

use crate::app::App;
use crate::jobs::{Job, finished};
use egui::{RichText, TextEdit};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Default)]
pub struct Device {
    pub open: bool,
    pub pin: String,
    /// What the panel last said about itself.
    info: Option<Value>,
    check: Option<Job<Result<Value, String>>>,
    download: Option<Job<Result<(), String>>>,
    /// The download waits for a yes.
    asking: bool,
    message: Option<Result<String, String>>,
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

pub fn show(ctx: &egui::Context, app: &mut App) {
    let mut d = std::mem::take(&mut app.device);
    if let Some(r) = finished(&mut d.check) {
        match r.and_then(|r| r) {
            Ok(v) => d.info = Some(v),
            Err(e) => (d.info, d.message, d.asking) = (None, Some(Err(e)), false),
        }
    }
    if let Some(r) = finished(&mut d.download) {
        d.message = Some(r.and_then(|r| r).map(|()| "Downloaded. The panel runs this project.".into()));
        if let Ok(b) = base(&app.settings.panel) {
            d.check = Some(Job::thread(ctx, move || read_info(&b)));
        }
    }
    let mut open = d.open;
    egui::Window::new("Download to panel").open(&mut open).default_pos([420.0, 120.0]).default_width(380.0).resizable(false).collapsible(false).show(ctx, |ui| {
        panel(ui, app, &mut d);
    });
    d.open = open;
    if d.asking && d.check.is_none() && d.info.is_some() {
        ask(ctx, app, &mut d);
    }
    app.device = d;
}

fn panel(ui: &mut egui::Ui, app: &mut App, d: &mut Device) {
    let ctx = ui.ctx().clone();
    let busy = d.check.is_some() || d.download.is_some();
    egui::Grid::new("device").num_columns(2).show(ui, |ui| {
        ui.label("Panel address");
        let r = ui.add(TextEdit::singleline(&mut app.settings.panel).hint_text("192.168.1.50").desired_width(200.0));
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
    });
    ui.weak("The PIN and the project travel unencrypted: use a network you trust.");
    let problems = app.problems.len();
    ui.horizontal(|ui| {
        let check = ui.add_enabled(!busy, egui::Button::new("Check"));
        let download = ui.add_enabled(!busy && problems == 0, egui::Button::new("Download"));
        let download = download.on_disabled_hover_text(if problems > 0 { "Fix the project's problems first" } else { "Busy" });
        if check.clicked() || download.clicked() {
            d.message = None;
            match base(&app.settings.panel) {
                Ok(b) => {
                    d.asking = download.clicked();
                    d.info = None;
                    d.check = Some(Job::thread(&ctx, move || read_info(&b)));
                }
                Err(e) => d.message = Some(Err(e)),
            }
        }
        if busy {
            ui.spinner();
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
        ui.label(format!("Runtime version {}", i["version"].as_str().unwrap_or("?")));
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
    let running = d.info.as_ref().and_then(|i| i["project"].as_str()).unwrap_or_default();
    egui::Modal::new(egui::Id::unique("ask_download")).show(ctx, |ui| {
        ui.set_max_width(400.0);
        ui.heading("Download?");
        ui.label(format!("\"{}\" replaces \"{running}\" on {}.", app.project.name, app.settings.panel));
        ui.label("The screens there change at once. Buttons that are down are released.");
        if !app.project.scripts.is_empty() {
            ui.label("Its Python scripts run on the panel.");
        }
        ui.horizontal(|ui| {
            if ui.button("Replace it").clicked() {
                d.asking = false;
                if let Ok(b) = base(&app.settings.panel) {
                    let (pin, project) = (d.pin.clone(), app.project.to_json());
                    d.download = Some(Job::thread(ctx, move || send(&b, &pin, &project)));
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
