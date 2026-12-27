// No console window behind the IDE on Windows
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod macos;

use hmi_ide::app::App;

struct Window {
    app: App,
    #[cfg(windows)]
    fitted: bool,
}

/// Where a window goes on a screen.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
struct Place {
    pos: egui::Pos2,
    /// Another size without the frame, if the wanted one doesn't fit. The window then starts
    /// maximized, and gets this size when that ends.
    smaller: Option<egui::Vec2>,
}

/// Centers the window above the taskbar. eframe only keeps its inside no larger than the
/// screen, and Windows puts it anywhere. `inner` and `outer`: its size without and with the frame.
#[cfg(any(windows, test))]
fn place(screen: egui::Vec2, inner: egui::Vec2, outer: egui::Vec2) -> Place {
    const TASKBAR: f32 = 48.0;
    let free = screen - egui::vec2(0.0, TASKBAR);
    let fits = outer.x <= free.x && outer.y <= free.y;
    let size = if fits { outer } else { outer.min(free * 0.9) };
    Place { pos: ((free - size) / 2.0).to_pos2(), smaller: (!fits).then(|| size - (outer - inner)) }
}

#[cfg(windows)]
fn fit(ctx: &egui::Context) {
    use egui::ViewportCommand as Cmd;
    let sizes = ctx.input(|i| {
        let v = i.viewport();
        Some((v.monitor_size?, v.inner_rect?.size(), v.outer_rect?.size()))
    });
    let Some((screen, inner, outer)) = sizes else { return };
    let p = place(screen, inner, outer);
    if let Some(size) = p.smaller {
        ctx.send_viewport_cmd(Cmd::InnerSize(size));
    }
    ctx.send_viewport_cmd(Cmd::OuterPosition(p.pos));
    if p.smaller.is_some() {
        ctx.send_viewport_cmd(Cmd::Maximized(true));
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        if !std::mem::replace(&mut self.fitted, true) {
            fit(ui.ctx());
        }
        #[cfg(target_os = "macos")]
        if let Some(path) = macos::take_files().pop() {
            self.app.request_open(ui.ctx(), path);
        }
        self.app.show(ui);
        #[cfg(target_os = "macos")]
        macos::set_unsaved(self.app.dirty());
    }

    fn on_exit(&mut self) {
        self.app.close();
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
    // Centered means on the main screen, which fit() counts on
    let options = eframe::NativeOptions { viewport, centered: cfg!(windows), ..Default::default() };
    let result = run(
        "RhubarbHMI Studio",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            {
                macos::set_context(&cc.egui_ctx);
                macos::remove_services();
            }
            let mut app = App::new(&cc.egui_ctx, hmi_ide::app::data_dir());
            if let Some(p) = path {
                app.open_file(&p);
            }
            Ok(Box::new(Window {
                app,
                #[cfg(windows)]
                fitted: false,
            }))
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

#[cfg(test)]
mod tests {
    use super::{Place, place};
    use egui::{Vec2, pos2, vec2};

    #[test]
    fn the_window_fits_the_screen() {
        let frame = vec2(16.0, 39.0);
        let wanted = vec2(1500.0, 920.0);
        let at = |screen: Vec2| {
            // As eframe limits it
            let inner = wanted.min(screen);
            let p = place(screen, inner, inner + frame);
            let end = p.pos + p.smaller.unwrap_or(inner) + frame;
            assert!(p.pos.x >= 0.0 && p.pos.y >= 0.0 && end.x <= screen.x && end.y <= screen.y - 48.0, "{screen}: {p:?}");
            p
        };
        assert_eq!(at(vec2(1920.0, 1080.0)), Place { pos: pos2(202.0, 36.5), smaller: None });
        // 1920x1080 at 125 %, 1366x768, and GitHub's PCs
        for (x, y) in [(1536.0, 864.0), (1366.0, 768.0), (1024.0, 768.0)] {
            let size = at(vec2(x, y)).smaller.unwrap();
            assert!(size.x >= 900.0 && size.y >= 560.0, "{size}");
        }
    }
}
