//! The objects and tags to drag onto a screen.

use egui::{CursorIcon, Response, RichText, Sense, Ui};
use hmi_core::{Kind, PlcType, Project};

/// What is being dragged to the screen.
#[derive(Debug, Clone)]
pub enum Dragged {
    New { kind: Kind, width: f64, height: f64 },
    /// Makes an object for the tag, or gives it to the object it is dropped on.
    Tag(String),
}

/// Name, object and size
type Item = (&'static str, Kind, f64, f64);

/// The groups, each with a hint
fn objects() -> [(&'static str, &'static str, Vec<Item>); 3] {
    [
        (
            "Basic objects",
            "Shapes and texts",
            vec![
                ("Line", Kind::Line(Default::default()), 200.0, 0.0),
                ("Rectangle", Kind::Rectangle(Default::default()), 200.0, 120.0),
                ("Circle", Kind::Circle(Default::default()), 120.0, 120.0),
                ("Text", Kind::Text(Default::default()), 160.0, 40.0),
            ],
        ),
        (
            "Elements",
            "Objects that show or change tags",
            vec![
                ("Button", Kind::Button(Default::default()), 160.0, 80.0),
                ("I/O field", Kind::IoField(Default::default()), 180.0, 50.0),
                ("Lamp", Kind::Lamp(Default::default()), 60.0, 60.0),
                ("Bar", Kind::Bar(Default::default()), 130.0, 300.0),
                ("Gauge", Kind::Gauge(Default::default()), 240.0, 240.0),
                ("Slider", Kind::Slider(Default::default()), 360.0, 90.0),
                ("Switch", Kind::Switch(Default::default()), 160.0, 50.0),
            ],
        ),
        (
            "Trends and alarms",
            "Values over time, and the alarms of the Alarms page",
            vec![
                ("Trend", Kind::Trend(Default::default()), 640.0, 320.0),
                ("Alarm list", Kind::AlarmList(Default::default()), 800.0, 320.0),
                ("Alarm indicator", Kind::AlarmIndicator(Default::default()), 180.0, 60.0),
            ],
        ),
    ]
}

/// The object made when a tag is dropped on the screen.
pub fn for_tag(name: &str, ty: PlcType) -> Dragged {
    if ty == PlcType::Bool {
        Dragged::New { kind: Kind::Lamp(hmi_core::Lamp { tag: name.into(), ..Default::default() }), width: 60.0, height: 60.0 }
    } else {
        let f = hmi_core::IoField { tag: name.into(), ..Default::default() };
        Dragged::New { kind: Kind::IoField(f), width: 180.0, height: 50.0 }
    }
}

/// Returns an object double-clicked, to put in the middle of the screen.
pub fn show(ui: &mut Ui, project: &Project, filter: &mut String) -> Option<Dragged> {
    let mut add = None;
    for (group, tip, items) in objects() {
        egui::CollapsingHeader::new(group).default_open(true).show(ui, |ui| {
            egui::Grid::new(group).num_columns(2).show(ui, |ui| {
                for (i, (name, kind, width, height)) in items.into_iter().enumerate() {
                    let d = Dragged::New { kind, width, height };
                    if source(ui, name, d.clone(), 80.0).on_hover_text("Drag it to the screen, or double-click").double_clicked() {
                        add = Some(d);
                    }
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        })
        .header_response
        .on_hover_text(tip);
    }
    egui::CollapsingHeader::new("Tags").default_open(true).show(ui, |ui| {
        if project.tags.is_empty() {
            ui.label(RichText::new("None yet: import them on the HMI tags page.").weak());
            return;
        }
        ui.add(egui::TextEdit::singleline(filter).hint_text("Find a tag").desired_width(f32::INFINITY));
        let find = filter.to_lowercase();
        let found: Vec<_> = project.tags.iter().filter(|t| t.name.to_lowercase().contains(&find)).collect();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().auto_shrink([false, true]).show_rows(ui, height, found.len(), |ui, rows| {
            for t in &found[rows] {
                let d = Dragged::Tag(t.name.clone());
                let r = source(ui, &t.name, d.clone(), 0.0);
                if r.on_hover_text(format!("{}, {}\nDrag it to the screen, or onto an object", t.data_type, t.node)).double_clicked() {
                    add = Some(d);
                }
            }
        });
    });
    add
}

fn source(ui: &mut Ui, text: &str, d: Dragged, width: f32) -> Response {
    let b = egui::Button::new(text).sense(Sense::click_and_drag());
    // Objects have one width; tag names can be longer than the panel.
    let b = if width > 0.0 { b.min_size(egui::vec2(width, 0.0)).wrap_mode(egui::TextWrapMode::Extend) } else { b.truncate() };
    let r = ui.add(b);
    r.dnd_set_drag_payload(d);
    r.on_hover_cursor(CursorIcon::Grab)
}
