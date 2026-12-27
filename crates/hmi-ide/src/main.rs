// No console window behind the IDE on Windows
#![cfg_attr(windows, windows_subsystem = "windows")]

use hmi_ide::app::App;

struct Window(App);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.show(ui);
    }

    fn on_exit(&mut self) {
        self.0.close();
    }
}

fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RhubarbHMI Studio")
        .with_app_id("rhubarbhmi-studio")
        .with_inner_size([1500.0, 920.0])
        .with_min_inner_size([900.0, 560.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/linux/icons/128.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let result = eframe::run_native(
        "RhubarbHMI Studio",
        options,
        Box::new(move |cc| {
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
