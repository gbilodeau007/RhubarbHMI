//! The properties and events of what is selected.

use crate::app::{App, Tab};
use crate::canvas::Arrange;
use crate::widgets;
use egui::{DragValue, Grid, RichText, TextEdit, Ui};
use hmi_core::{Action, Align, PEN_COLORS, Zone, Animations, Appearance, Direction, IoMode, Kind, Motion, PlcType, Project, Range, Visibility};

fn row<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.label(label);
    let r = f(ui);
    ui.end_row();
    r
}

fn number(ui: &mut Ui, label: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>) {
    row(ui, label, |ui| ui.add(DragValue::new(v).speed(1.0).range(range).max_decimals(3)));
}

fn text(ui: &mut Ui, label: &str, v: &mut String) {
    row(ui, label, |ui| ui.add(TextEdit::multiline(v).desired_rows(1).desired_width(170.0)));
}

fn color(ui: &mut Ui, label: &str, v: &mut String) {
    row(ui, label, |ui| ui.push_id(label, |ui| widgets::color(ui, v)));
}

fn align(ui: &mut Ui, v: &mut Align) {
    row(ui, "Align", |ui| {
        ui.horizontal(|ui| {
            for (a, name) in [(Align::Left, "Left"), (Align::Center, "Center"), (Align::Right, "Right")] {
                ui.selectable_value(v, a, name);
            }
        })
    });
}

fn range(ui: &mut Ui, min: &mut f64, max: &mut f64) {
    row(ui, "Minimum", |ui| ui.add(DragValue::new(min).speed(1.0)));
    row(ui, "Maximum", |ui| ui.add(DragValue::new(max).speed(1.0)));
}

fn direction(ui: &mut Ui, d: &mut Direction) {
    row(ui, "Direction", |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(d, Direction::Up, "Up");
            ui.selectable_value(d, Direction::Right, "Right");
        })
    });
}

/// A limit that can be off.
fn limit(ui: &mut Ui, label: &str, v: &mut Option<f64>, start: f64) {
    row(ui, label, |ui| {
        ui.horizontal(|ui| {
            let mut on = v.is_some();
            if ui.checkbox(&mut on, "").changed() {
                *v = on.then_some(start);
            }
            match v {
                Some(x) => drop(ui.add(DragValue::new(x).speed(1.0).max_decimals(6))),
                None => drop(ui.weak("none")),
            }
        })
    });
}

pub fn show(ui: &mut Ui, app: &mut App, screen: usize) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let selected: Vec<usize> = {
            let s = &app.project.screens[screen];
            app.selection.iter().filter_map(|n| s.objects.iter().position(|o| o.name == *n)).collect()
        };
        match selected[..] {
            [] => screen_properties(ui, app, screen),
            [i] => object_properties(ui, app, screen, i),
            _ => several(ui, app, selected.len()),
        }
    });
}

fn screen_properties(ui: &mut Ui, app: &mut App, screen: usize) {
    ui.strong("Screen");
    Grid::new("screen_props").num_columns(2).show(ui, |ui| {
        let current = app.project.screens[screen].name.clone();
        let new = row(ui, "Name", |ui| widgets::name(ui, ("screen", screen), &current, 170.0, |n| app.project.screen(n).is_some()).1);
        if let Some(n) = new {
            app.rename_screen(&current, &n);
        }
        color(ui, "Background", &mut app.project.screens[screen].background);
        row(ui, "Start screen", |ui| {
            let mut on = app.project.start_screen == app.project.screens[screen].name;
            if ui.add_enabled(!on, egui::Checkbox::new(&mut on, "")).changed() {
                app.project.start_screen = app.project.screens[screen].name.clone();
            }
        });
    });
    ui.add_space(6.0);
    ui.label(RichText::new("When it opens").strong()).on_hover_text("For whoever may operate; not for those who only watch");
    let project = app.project.clone();
    actions(ui, &mut app.project.screens[screen].on_open, &project, false);
    ui.add_space(8.0);
    ui.weak("Drag objects from the toolbox to the screen. Select an object to see its properties and events.");
}

fn several(ui: &mut Ui, app: &mut App, count: usize) {
    ui.strong(format!("{count} objects selected"));
    ui.weak("They align to the one selected first.");
    let mut how = None;
    Grid::new("arrange").num_columns(3).show(ui, |ui| {
        for line in [
            [(Arrange::Left, "Left"), (Arrange::Center, "Center"), (Arrange::Right, "Right")].as_slice(),
            &[(Arrange::Top, "Top"), (Arrange::Middle, "Middle"), (Arrange::Bottom, "Bottom")],
            &[(Arrange::SameWidth, "Same width"), (Arrange::SameHeight, "Same height")],
            &[(Arrange::SpreadAcross, "Spread across"), (Arrange::SpreadDown, "Spread down")],
        ] {
            for (a, name) in line {
                if ui.button(*name).clicked() {
                    how = Some(*a);
                }
            }
            ui.end_row();
        }
    });
    if let Some(a) = how {
        app.arrange(a);
    }
}

fn object_properties(ui: &mut Ui, app: &mut App, screen: usize, i: usize) {
    let project = app.project.clone();
    let s = &mut app.project.screens[screen];
    let current = s.objects[i].name.clone();
    ui.strong(s.objects[i].kind.label().replace('_', " "));
    let is_button = matches!(s.objects[i].kind, Kind::Button(_));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.tab, Tab::Properties, "Properties");
        if is_button {
            ui.selectable_value(&mut app.tab, Tab::Events, "Events");
        }
        ui.selectable_value(&mut app.tab, Tab::Animations, "Animations");
    });
    ui.separator();
    match (app.tab, &mut s.objects[i].kind) {
        (Tab::Events, Kind::Button(b)) => return events(ui, b, &project),
        (Tab::Animations, _) => {
            let o = &mut s.objects[i];
            return ui.push_id(i, |ui| animations(ui, &mut o.animations, &o.kind, &project)).inner;
        }
        _ => {}
    }
    Grid::new(("object_props", i)).num_columns(2).show(ui, |ui| {
        let taken = |n: &str| project.screens[screen].object(n).is_some();
        if let Some(n) = row(ui, "Name", |ui| widgets::name(ui, ("object", screen, i), &current, 170.0, taken).1) {
            app.selection = vec![n.clone()];
            s.objects[i].name = n;
        }
        let o = &mut s.objects[i];
        let any = -10_000.0..=10_000.0;
        let size = if matches!(o.kind, Kind::Line(_)) { any.clone() } else { 1.0..=10_000.0 };
        number(ui, "X", &mut o.x, any.clone());
        number(ui, "Y", &mut o.y, any);
        number(ui, "Width", &mut o.width, size.clone());
        number(ui, "Height", &mut o.height, size);
        ui.separator();
        ui.separator();
        ui.end_row();
        kind(ui, &mut o.kind, &project);
    });
}

fn kind(ui: &mut Ui, k: &mut Kind, project: &Project) {
    let font = 6.0..=400.0;
    match k {
        Kind::Line(l) => {
            color(ui, "Color", &mut l.color);
            number(ui, "Thickness", &mut l.thickness, 0.5..=200.0);
        }
        Kind::Rectangle(r) => {
            color(ui, "Fill", &mut r.fill);
            color(ui, "Border", &mut r.border_color);
            number(ui, "Border width", &mut r.border_width, 0.0..=100.0);
            number(ui, "Corner radius", &mut r.corner_radius, 0.0..=1000.0);
        }
        Kind::Circle(c) => {
            color(ui, "Fill", &mut c.fill);
            color(ui, "Border", &mut c.border_color);
            number(ui, "Border width", &mut c.border_width, 0.0..=100.0);
        }
        Kind::Text(t) => {
            text(ui, "Text", &mut t.text);
            number(ui, "Font size", &mut t.font_size, font);
            row(ui, "Bold", |ui| ui.checkbox(&mut t.bold, ""));
            color(ui, "Color", &mut t.color);
            align(ui, &mut t.align);
        }
        Kind::Button(b) => {
            text(ui, "Text", &mut b.text);
            number(ui, "Font size", &mut b.font_size, font);
            color(ui, "Text color", &mut b.color);
            color(ui, "Fill", &mut b.fill);
        }
        Kind::IoField(f) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "io", &mut f.tag, project, |_| true));
            row(ui, "Mode", |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut f.mode, IoMode::Output, "Output");
                    ui.selectable_value(&mut f.mode, IoMode::InputOutput, "Input/output");
                })
            });
            let ty = project.tag_type(&f.tag);
            if matches!(ty, Ok(PlcType::Real | PlcType::LReal)) {
                row(ui, "Decimals", |ui| ui.add(DragValue::new(&mut f.decimals).range(0..=10)));
            }
            row(ui, "Unit", |ui| ui.add(TextEdit::singleline(&mut f.unit).desired_width(80.0)));
            if f.mode == IoMode::InputOutput && ty.is_ok_and(PlcType::is_numeric) {
                limit(ui, "Lowest input", &mut f.min, 0.0);
                limit(ui, "Highest input", &mut f.max, 100.0);
            }
            number(ui, "Font size", &mut f.font_size, font);
            color(ui, "Text color", &mut f.color);
            color(ui, "Fill", &mut f.fill);
            align(ui, &mut f.align);
        }
        Kind::Lamp(l) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "lamp", &mut l.tag, project, |t| t != PlcType::String));
            color(ui, "On color", &mut l.on_color);
            color(ui, "Off color", &mut l.off_color);
        }
        Kind::Bar(b) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "bar", &mut b.tag, project, PlcType::is_numeric));
            range(ui, &mut b.min, &mut b.max);
            direction(ui, &mut b.direction);
            row(ui, "Scale", |ui| ui.checkbox(&mut b.scale, ""));
            color(ui, "Bar color", &mut b.color);
            color(ui, "Background", &mut b.background);
        }
        Kind::Gauge(g) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "gauge", &mut g.tag, project, PlcType::is_numeric));
            range(ui, &mut g.min, &mut g.max);
            if matches!(project.tag_type(&g.tag), Ok(PlcType::Real | PlcType::LReal)) {
                row(ui, "Decimals", |ui| ui.add(DragValue::new(&mut g.decimals).range(0..=10)));
            }
            row(ui, "Unit", |ui| ui.add(TextEdit::singleline(&mut g.unit).desired_width(80.0)));
            color(ui, "Needle", &mut g.color);
            color(ui, "Background", &mut g.background);
            row(ui, "Zones", |ui| {
                ui.vertical(|ui| {
                    let mut remove = None;
                    for (i, z) in g.zones.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                from_to(ui, &mut z.from, &mut z.to);
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                            widgets::color(ui, &mut z.color);
                        });
                    }
                    if let Some(i) = remove {
                        g.zones.remove(i);
                    }
                    if ui.button("Add zone").on_hover_text("A colored part of the scale").clicked() {
                        let from = g.min + (g.max - g.min) * 0.8;
                        g.zones.push(Zone { from, to: g.max, ..Default::default() });
                    }
                })
            });
        }
        Kind::Slider(s) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "slider", &mut s.tag, project, PlcType::is_numeric));
            range(ui, &mut s.min, &mut s.max);
            row(ui, "Step", |ui| ui.add(DragValue::new(&mut s.step).speed(0.1).range(0.0..=f64::MAX).max_decimals(6)).on_hover_text("0: as fine as the screen allows"));
            direction(ui, &mut s.direction);
            row(ui, "Scale", |ui| ui.checkbox(&mut s.scale, ""));
            color(ui, "Slider color", &mut s.color);
            color(ui, "Track", &mut s.background);
        }
        Kind::Switch(s) => {
            row(ui, "Tag", |ui| widgets::tag(ui, "switch", &mut s.tag, project, |t| t == PlcType::Bool));
            text(ui, "Text on", &mut s.on_text);
            text(ui, "Text off", &mut s.off_text);
            number(ui, "Font size", &mut s.font_size, font);
            color(ui, "On color", &mut s.on_color);
            color(ui, "Off color", &mut s.off_color);
            color(ui, "Text color", &mut s.color);
        }
        Kind::Trend(t) => {
            range(ui, &mut t.min, &mut t.max);
            row(ui, "Time shown", |ui| {
                let (unit, name) = match t.seconds {
                    s if s >= 3600 && s % 3600 == 0 => (3600, "hours"),
                    s if s >= 60 && s % 60 == 0 => (60, "minutes"),
                    _ => (1, "seconds"),
                };
                ui.horizontal(|ui| {
                    let mut n = t.seconds / unit;
                    if ui.add(DragValue::new(&mut n).range(1..=hmi_core::TREND_MAX_SECONDS / unit)).changed() {
                        t.seconds = n * unit;
                    }
                    let mut to = unit;
                    egui::ComboBox::from_id_salt("unit").width(80.0).selected_text(name).show_ui(ui, |ui| {
                        for (u, name) in [(1, "seconds"), (60, "minutes"), (3600, "hours")] {
                            ui.selectable_value(&mut to, u, name);
                        }
                    });
                    if to != unit {
                        t.seconds = (n * to).clamp(10, hmi_core::TREND_MAX_SECONDS);
                    }
                })
            });
            color(ui, "Background", &mut t.background);
            row(ui, "Curves", |ui| {
                ui.vertical(|ui| {
                    let mut remove = None;
                    for (i, p) in t.pens.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            widgets::tag(ui, "pen", &mut p.tag, project, |t| t != PlcType::String);
                            ui.horizontal(|ui| {
                                widgets::color(ui, &mut p.color);
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = remove {
                        t.pens.remove(i);
                    }
                    let room = t.pens.len() < PEN_COLORS.len();
                    if ui.add_enabled(room, egui::Button::new("Add curve")).on_hover_text("Or drop a tag on the trend").clicked() {
                        t.add_pen(String::new());
                    }
                })
            });
        }
        Kind::AlarmList(a) => {
            number(ui, "Font size", &mut a.font_size, font);
            color(ui, "Background", &mut a.background);
        }
        Kind::AlarmIndicator(a) => {
            row(ui, "Opens screen", |ui| {
                egui::ComboBox::from_id_salt("opens")
                    .selected_text(if a.screen.is_empty() { "(none)" } else { &a.screen })
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut a.screen, String::new(), "(none)");
                        for s in &project.screens {
                            ui.selectable_value(&mut a.screen, s.name.clone(), &s.name);
                        }
                    })
            });
            number(ui, "Font size", &mut a.font_size, font);
        }
    }
}

fn events(ui: &mut Ui, b: &mut hmi_core::Button, project: &Project) {
    let mut jog = None;
    egui::ComboBox::from_id_salt("quick").selected_text("Set up for a Bool…").width(170.0).show_ui(ui, |ui| {
        for t in project.tags.iter().filter(|t| t.data_type == PlcType::Bool) {
            ui.menu_button(&t.name, |ui| {
                for (i, how) in ["On while pressed", "Switch on", "Switch off", "Toggle"].into_iter().enumerate() {
                    if ui.button(how).clicked() {
                        jog = Some((t.name.clone(), i));
                    }
                }
            });
        }
    });
    if let Some((tag, how)) = jog {
        (b.on_press, b.on_release, b.on_click) = match how {
            0 => (vec![Action::SetBit { tag: tag.clone() }], vec![Action::ResetBit { tag }], vec![]),
            1 => (vec![], vec![], vec![Action::SetBit { tag }]),
            2 => (vec![Action::ResetBit { tag }], vec![], vec![]),
            _ => (vec![], vec![], vec![Action::InvertBit { tag }]),
        };
    }
    for (title, tip, list) in [
        ("Press", "When the button goes down", &mut b.on_press),
        ("Release", "When it comes up, and also if the browser or the connection is lost meanwhile", &mut b.on_release),
        ("Click", "When it comes up with the finger still on it", &mut b.on_click),
    ] {
        ui.add_space(6.0);
        ui.label(RichText::new(title).strong()).on_hover_text(tip);
        ui.push_id(title, |ui| actions(ui, list, project, true));
    }
}

const FUNCTIONS: [&str; 7] = ["Set bit", "Reset bit", "Invert bit", "Set value", "Run script", "Change screen", "Exit to desktop"];

fn function(i: usize, tag: String) -> Action {
    match i {
        0 => Action::SetBit { tag },
        1 => Action::ResetBit { tag },
        2 => Action::InvertBit { tag },
        3 => Action::SetValue { tag, value: "0".into() },
        4 => Action::RunScript { script: String::new() },
        5 => Action::ChangeScreen { screen: String::new() },
        _ => Action::ExitToDesktop,
    }
}

/// `screens`: whether they may leave the screen.
fn actions(ui: &mut Ui, list: &mut Vec<Action>, project: &Project, screens: bool) {
    let functions = &FUNCTIONS[..if screens { 7 } else { 5 }];
    let mut remove = None;
    for (i, a) in list.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let now = match a {
                        Action::SetBit { .. } => 0,
                        Action::ResetBit { .. } => 1,
                        Action::InvertBit { .. } => 2,
                        Action::SetValue { .. } => 3,
                        Action::RunScript { .. } => 4,
                        Action::ChangeScreen { .. } => 5,
                        Action::ExitToDesktop => 6,
                    };
                    let mut f = now;
                    egui::ComboBox::from_id_salt("function").selected_text(FUNCTIONS[f]).width(130.0).show_ui(ui, |ui| {
                        for (k, name) in functions.iter().enumerate() {
                            ui.selectable_value(&mut f, k, *name);
                        }
                    });
                    if f != now {
                        *a = function(f, a.tag().unwrap_or_default().to_string());
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                let bits = matches!(a, Action::SetBit { .. } | Action::ResetBit { .. } | Action::InvertBit { .. });
                if let Some(t) = a.tag_mut() {
                    widgets::tag(ui, "tag", t, project, if bits { |t| t == PlcType::Bool } else { |_| true });
                }
                match a {
                    Action::SetValue { value, .. } => {
                        ui.horizontal(|ui| {
                            ui.label("Value");
                            ui.add(TextEdit::singleline(value).desired_width(120.0));
                        });
                    }
                    Action::RunScript { script } => {
                        egui::ComboBox::from_id_salt("script")
                            .selected_text(if script.is_empty() { "(no script)".to_string() } else { script.clone() })
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                if project.scripts.is_empty() {
                                    ui.weak("Write one on the Scripts page first");
                                }
                                for s in &project.scripts {
                                    ui.selectable_value(script, s.name.clone(), &s.name);
                                }
                            });
                    }
                    Action::ChangeScreen { screen } => {
                        egui::ComboBox::from_id_salt("screen")
                            .selected_text(if screen.is_empty() { "(no screen)".to_string() } else { screen.clone() })
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                for s in &project.screens {
                                    ui.selectable_value(screen, s.name.clone(), &s.name);
                                }
                            });
                    }
                    Action::ExitToDesktop => drop(ui.weak("On the panel's own screen. The RhubarbHMI window there starts the HMI again.")),
                    _ => {}
                }
            });
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    ui.menu_button("Add function", |ui| {
        for (k, name) in functions.iter().enumerate() {
            if ui.button(*name).clicked() {
                list.push(function(k, String::new()));
            }
        }
    });
}

/// An animation that can be off; `f` shows it when on.
fn optional<T: Default>(ui: &mut Ui, title: &str, tip: &str, v: &mut Option<T>, f: impl FnOnce(&mut Ui, &mut T)) {
    let mut on = v.is_some();
    if ui.checkbox(&mut on, RichText::new(title).strong()).on_hover_text(tip).changed() {
        *v = on.then(T::default);
    }
    if let Some(v) = v {
        ui.push_id(title, |ui| ui.indent(title, |ui| f(ui, v)));
    }
    ui.add_space(4.0);
}

fn from_to(ui: &mut Ui, from: &mut f64, to: &mut f64) {
    ui.add(DragValue::new(from).speed(1.0).max_decimals(6));
    ui.label("to");
    ui.add(DragValue::new(to).speed(1.0).max_decimals(6));
}

fn optional_color(ui: &mut Ui, label: &str, v: &mut Option<String>) {
    ui.horizontal(|ui| {
        let mut on = v.is_some();
        if ui.checkbox(&mut on, label).changed() {
            *v = on.then(|| "#d64545".to_string());
        }
        if let Some(c) = v {
            ui.push_id(label, |ui| widgets::color(ui, c));
        }
    });
}

fn animations(ui: &mut Ui, a: &mut Animations, kind: &Kind, project: &Project) {
    ui.weak("How the object changes with tags. They show in the preview.");
    ui.add_space(4.0);
    let number: fn(PlcType) -> bool = |t| t != PlcType::String;
    // What the two colors of a range mean for this object
    let (fill, line) = match kind {
        Kind::Line(_) => (None, Some("Color")),
        Kind::Text(_) => (None, Some("Color")),
        Kind::Rectangle(_) | Kind::Circle(_) => (Some("Fill"), Some("Border")),
        Kind::Button(_) | Kind::IoField(_) => (Some("Fill"), Some("Text")),
        Kind::Lamp(_) => (Some("Color"), None),
        Kind::Bar(_) => (Some("Background"), Some("Bar")),
        Kind::Gauge(_) => (Some("Background"), Some("Needle")),
        Kind::Slider(_) => (Some("Track"), Some("Slider")),
        Kind::Switch(_) => (Some("Switch"), Some("Text")),
        Kind::Trend(_) | Kind::AlarmList(_) => (Some("Background"), None),
        Kind::AlarmIndicator(_) => (Some("Fill"), Some("Text")),
    };
    optional(ui, "Appearance", "Colors and flashing; the first range that fits counts", &mut a.appearance, |ui, a: &mut Appearance| {
        widgets::tag(ui, "tag", &mut a.tag, project, number);
        let mut remove = None;
        for (i, r) in a.ranges.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        from_to(ui, &mut r.from, &mut r.to);
                        if ui.button("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                    if let Some(name) = fill {
                        optional_color(ui, name, &mut r.fill);
                    }
                    if let Some(name) = line {
                        optional_color(ui, name, &mut r.color);
                    }
                    ui.checkbox(&mut r.flash, "Flashing");
                });
            });
        }
        if let Some(i) = remove {
            a.ranges.remove(i);
        }
        if ui.button("Add range").clicked() {
            a.ranges.push(Range::default());
        }
    });
    optional(ui, "Visibility", "A Bool counts as 0 or 1", &mut a.visibility, |ui, v: &mut Visibility| {
        widgets::tag(ui, "tag", &mut v.tag, project, number);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut v.hide, false, "Show");
            ui.selectable_value(&mut v.hide, true, "Hide");
            ui.label("from");
            from_to(ui, &mut v.from, &mut v.to);
        });
    });
    for (title, unit, m) in [
        ("Move across", "pixels to the right", &mut a.move_x),
        ("Move down", "pixels down", &mut a.move_y),
        ("Rotate", "degrees clockwise", &mut a.rotate),
    ] {
        optional(ui, title, "From where it is drawn, in proportion to the value", m, |ui, m: &mut Motion| {
            widgets::tag(ui, "tag", &mut m.tag, project, number);
            ui.horizontal(|ui| {
                ui.label("Values");
                from_to(ui, &mut m.from, &mut m.to);
            });
            ui.horizontal(|ui| {
                ui.label("By");
                ui.add(DragValue::new(&mut m.by).speed(1.0));
                ui.label(unit);
            });
        });
    }
}
