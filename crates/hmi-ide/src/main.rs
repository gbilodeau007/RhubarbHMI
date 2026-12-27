// No console window behind the IDE on Windows
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod macos;

use hmi_ide::app::App;

struct Window(App);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        if let Some(path) = macos::take_files().pop() {
            self.0.request_open(ui.ctx(), path);
        }
        self.0.show(ui);
        #[cfg(target_os = "macos")]
        macos::set_unsaved(self.0.dirty());
    }

    fn on_exit(&mut self) {
        self.0.close();
    }
}

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    macos::add_python_paths();
    // Old macOS versions give apps started from Finder a -psn_ process number
    let path = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with("-psn_")).map(std::path::PathBuf::from);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RhubarbHMI Studio")
        .with_app_id("rhubarbhmi-studio")
        .with_inner_size([1500.0, 920.0])
        .with_min_inner_size([900.0, 560.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/linux/icons/128.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let result = run(
        "RhubarbHMI Studio",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            macos::set_context(&cc.egui_ctx);
            let mut app = App::new(&cc.egui_ctx, hmi_ide::app::data_dir());
            if let Some(p) = path {
                app.open_file(&p);
            }
            Ok(Box::new(Window(app)))
        }),
    );
    if let Err(e) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("RhubarbHMI Studio")
            .set_description(format!("RhubarbHMI Studio could not start its graphics:\n\n{e}"))
            .show();
    }
    result
}

#[cfg(not(target_os = "macos"))]
fn run(name: &str, options: eframe::NativeOptions, creator: eframe::AppCreator<'_>) -> eframe::Result {
    eframe::run_native(name, options, creator)
}

/// On macOS, Studio makes the event loop itself, to add its handlers before the app finishes
/// launching.
#[cfg(target_os = "macos")]
fn run(name: &str, options: eframe::NativeOptions, creator: eframe::AppCreator<'_>) -> eframe::Result {
    let event_loop = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    macos::add_handlers();
    let mut app = eframe::create_native(name, options, creator, &event_loop);
    event_loop.run_app(&mut app)?;
    Ok(())
}
