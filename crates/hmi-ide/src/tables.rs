//! The pages for HMI tags, connections and the project's settings.

use crate::app::App;
use crate::widgets;
use egui::{ComboBox, DragValue, Grid, RichText, TextEdit, Ui};
use hmi_core::{Alarm, Class, Connection, Panel, PlcType, Security, Tag, When, free_name};

pub fn tags(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.heading("HMI tags");
        ui.add_space(12.0);
        if ui.button("Add tag").clicked() {
            let name = free_name("Tag_1", |n| app.project.tag_index(n).is_some());
            let connection = app.project.connections.first().map(|c| c.name.clone()).unwrap_or_default();
            app.project.tags.push(Tag { node: format!("ns=2;s=Tags.{name}"), name, connection, data_type: PlcType::Bool, comment: String::new() });
        }
        if ui.button("Import from RhubarbPi project…").on_hover_text("The tags of its TPO_OPCUA").clicked() {
            app.pick_piproj();
        }
        if ui.button("Import from OPC UA server…").on_hover_text("Reads the tags of a PLC that is running").clicked() {
            app.import_from_server();
        }
        ui.add(TextEdit::singleline(&mut app.tag_filter).hint_text("Find").desired_width(140.0));
    });
    ui.separator();
    if app.project.tags.is_empty() {
        ui.label("No tags yet. Import them from your PLC program, or add them one by one.");
        return;
    }
    const W: [f32; 6] = [190.0, 110.0, 80.0, 260.0, 200.0, 60.0];
    let cell = |ui: &mut Ui, w: f32, f: &mut dyn FnMut(&mut Ui)| {
        let size = egui::vec2(w, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(w);
            f(ui);
        });
    };
    let find = app.tag_filter.to_lowercase();
    let shown: Vec<usize> = (0..app.project.tags.len())
        .filter(|i| {
            let t = &app.project.tags[*i];
            t.name.to_lowercase().contains(&find) || t.node.to_lowercase().contains(&find)
        })
        .collect();
    let connections: Vec<String> = app.project.connections.iter().map(|c| c.name.clone()).collect();
    let (mut rename, mut remove) = (None, None);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                for (name, w) in ["Name", "Connection", "Type", "OPC UA node", "Comment", ""].into_iter().zip(W) {
                    cell(ui, w, &mut |ui| drop(ui.strong(name)));
                }
            });
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, height, shown.len(), |ui, rows| {
                for &i in &shown[rows] {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let current = app.project.tags[i].name.clone();
                            cell(ui, W[0], &mut |ui| {
                                let taken = |n: &str| app.project.tag_index(n).is_some();
                                if let Some(n) = widgets::name(ui, ("tag", i), &current, W[0], taken).1 {
                                    rename = Some((current.clone(), n));
                                }
                            });
                            let used = app.project.tag_used(&current);
                            let t = &mut app.project.tags[i];
                            cell(ui, W[1], &mut |ui| {
                                ComboBox::from_id_salt("c").width(W[1] - 8.0).selected_text(&t.connection).show_ui(ui, |ui| {
                                    for c in &connections {
                                        ui.selectable_value(&mut t.connection, c.clone(), c);
                                    }
                                });
                            });
                            cell(ui, W[2], &mut |ui| {
                                ComboBox::from_id_salt("t").width(W[2] - 8.0).selected_text(t.data_type.name()).show_ui(ui, |ui| {
                                    for ty in PlcType::ALL {
                                        ui.selectable_value(&mut t.data_type, ty, ty.name());
                                    }
                                });
                            });
                            cell(ui, W[3], &mut |ui| drop(ui.add(TextEdit::singleline(&mut t.node).desired_width(W[3]))));
                            cell(ui, W[4], &mut |ui| drop(ui.add(TextEdit::singleline(&mut t.comment).desired_width(W[4]))));
                            cell(ui, W[5], &mut |ui| {
                                let tip = if used { "A screen, script or alarm uses it" } else { "Nothing uses it" };
                                if ui.button("Delete").on_hover_text(tip).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    });
                }
            });
        });
    });
    if let Some((from, to)) = rename {
        app.project.rename_tag(&from, &to);
    }
    if let Some(i) = remove {
        app.project.tags.remove(i);
    }
}

pub fn connections(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.heading("Connections");
        ui.add_space(12.0);
        if ui.button("Add connection").clicked() {
            let name = free_name("PLC_1", |n| app.project.connections.iter().any(|c| c.name == n));
            app.project.connections.push(Connection { name, ..hmi_core::Project::new("").connections.remove(0) });
        }
    });
    ui.separator();
    let (mut rename, mut remove) = (None, None);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let names: Vec<String> = app.project.connections.iter().map(|c| c.name.clone()).collect();
        for (i, c) in app.project.connections.iter_mut().enumerate() {
            ui.group(|ui| {
                Grid::new(("connection", i)).num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    let current = c.name.clone();
                    if let Some(n) = widgets::name(ui, ("connection_name", i), &current, 200.0, |n| names.iter().any(|x| x == n)).1 {
                        rename = Some((current.clone(), n));
                    }
                    ui.end_row();
                    ui.label("OPC UA server");
                    ui.add(TextEdit::singleline(&mut c.url).desired_width(320.0));
                    ui.end_row();
                    if c.url.contains("127.0.0.1") || c.url.contains("localhost") {
                        ui.label("");
                        ui.label(RichText::new("The PLC program runs on the same Raspberry Pi as the panel. In a preview, it means this computer.").weak());
                        ui.end_row();
                    }
                    ui.label("Security");
                    let text = |s| match s {
                        Security::None => "None",
                        Security::Sign => "Signed",
                        Security::SignAndEncrypt => "Signed and encrypted",
                    };
                    ComboBox::from_id_salt(("security", i)).selected_text(text(c.security)).show_ui(ui, |ui| {
                        for s in [Security::None, Security::Sign, Security::SignAndEncrypt] {
                            ui.selectable_value(&mut c.security, s, text(s));
                        }
                    });
                    ui.end_row();
                    ui.label("User").on_hover_text("Empty: no login");
                    ui.add(TextEdit::singleline(&mut c.user).desired_width(200.0));
                    ui.end_row();
                    if !c.user.is_empty() {
                        ui.label("Password");
                        let p = app.passwords.entry(c.name.clone()).or_default();
                        ui.add(TextEdit::singleline(p).password(true).desired_width(200.0));
                        ui.end_row();
                        ui.label("");
                        ui.label(
                            RichText::new(format!(
                                "Only for importing tags and previews, until the IDE closes: it is not saved. On the panel, set it with\nrhubarbhmi-runtime --set-password {}",
                                c.name
                            ))
                            .weak(),
                        );
                        ui.end_row();
                    }
                    ui.label("Update every");
                    ui.add(DragValue::new(&mut c.update_ms).range(50..=60_000).suffix(" ms"));
                    ui.end_row();
                });
                let used = app.project.tags.iter().filter(|t| t.connection == c.name).count();
                ui.horizontal(|ui| {
                    if ui.add_enabled(used == 0, egui::Button::new("Delete")).on_disabled_hover_text("Tags use it").clicked() {
                        remove = Some(i);
                    }
                    ui.weak(format!("{used} tags"));
                });
            });
        }
    });
    if let Some((from, to)) = rename {
        if let Some(p) = app.passwords.remove(&from) {
            app.passwords.insert(to.clone(), p);
        }
        app.project.rename_connection(&from, &to);
    }
    if let Some(i) = remove {
        app.project.connections.remove(i);
    }
}

pub fn settings(ui: &mut Ui, app: &mut App) {
    ui.heading("Project settings");
    ui.separator();
    let p = &mut app.project;
    Grid::new("settings").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        ui.add(TextEdit::singleline(&mut p.name).desired_width(260.0));
        ui.end_row();
        ui.label("Comment");
        ui.add(TextEdit::multiline(&mut p.comment).desired_rows(3).desired_width(260.0));
        ui.end_row();
        ui.label("Panel");
        let sizes = [
            ("7\" Touch Display 2, landscape", Panel { width: 1280, height: 720 }),
            ("7\" Touch Display 2, portrait", Panel { width: 720, height: 1280 }),
        ];
        let now = sizes.iter().find(|(_, s)| *s == p.panel).map_or("Other size", |(n, _)| *n);
        ComboBox::from_id_salt("panel").selected_text(now).width(240.0).show_ui(ui, |ui| {
            for (name, size) in sizes {
                ui.selectable_value(&mut p.panel, size, name);
            }
        });
        ui.end_row();
        ui.label("Size");
        ui.horizontal(|ui| {
            ui.add(DragValue::new(&mut p.panel.width).range(100..=8000));
            ui.label("×");
            ui.add(DragValue::new(&mut p.panel.height).range(100..=8000));
            ui.label("pixels");
        });
        ui.end_row();
        ui.label("Start screen");
        ComboBox::from_id_salt("start").selected_text(&p.start_screen).width(240.0).show_ui(ui, |ui| {
            for s in &p.screens {
                ui.selectable_value(&mut p.start_screen, s.name.clone(), &s.name);
            }
        });
        ui.end_row();
    });
}

pub fn alarms(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.heading("Alarms");
        ui.add_space(12.0);
        if ui.button("Add alarm").clicked() {
            let name = free_name("Alarm_1", |n| app.project.alarms.iter().any(|a| a.name == n));
            app.project.alarms.push(Alarm { name, ..Default::default() });
        }
    });
    ui.weak("The runtime watches them on every screen. Show them with an alarm list and an alarm indicator from the toolbox.");
    ui.separator();
    if app.project.alarms.is_empty() {
        ui.label("No alarms yet.");
        return;
    }
    let project = app.project.clone();
    let (mut rename, mut remove) = (None, None);
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        Grid::new("alarms").num_columns(9).striped(true).show(ui, |ui| {
            for (title, tip) in [
                ("Name", "Only for you"),
                ("Text", "What the operator reads"),
                ("Class", "An error stays in the list until the operator acknowledges it; a warning leaves by itself"),
                ("Tag", ""),
                ("Comes when", ""),
                ("Limit", ""),
                ("Deadband", "How far the value must come back from the limit before the alarm is gone"),
                ("Delay", "How long it must last before the alarm comes"),
                ("", ""),
            ] {
                let r = ui.strong(title);
                if !tip.is_empty() {
                    r.on_hover_text(tip);
                }
            }
            ui.end_row();
            for (i, a) in app.project.alarms.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    // A grid gives a field only what the column had before.
                    ui.set_min_width(130.0);
                    let current = a.name.clone();
                    let taken = |n: &str| project.alarms.iter().any(|a| a.name == n);
                    if let Some(n) = widgets::name(ui, ("alarm", i), &current, 130.0, taken).1 {
                        rename = Some((i, n));
                    }
                });
                ui.push_id(("text", i), |ui| {
                    ui.set_min_width(260.0);
                    ui.add(TextEdit::singleline(&mut a.text).desired_width(260.0))
                });
                ComboBox::from_id_salt(("class", i)).width(80.0).selected_text(if a.class == Class::Error { "Error" } else { "Warning" }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut a.class, Class::Error, "Error");
                    ui.selectable_value(&mut a.class, Class::Warning, "Warning");
                });
                ui.push_id(("tag", i), |ui| {
                    let before = a.tag.clone();
                    widgets::tag(ui, "tag", &mut a.tag, &project, |t| t != PlcType::String);
                    if a.tag != before {
                        // A condition that fits the new tag
                        let bool = project.tag_type(&a.tag) == Ok(PlcType::Bool);
                        if bool == a.when.compares() {
                            a.when = if bool { When::On } else { When::Above };
                        }
                    }
                });
                let text = |w| match w {
                    When::On => "is on",
                    When::Off => "is off",
                    When::Above => "is above",
                    When::Below => "is below",
                };
                let all: &[When] = match project.tag_type(&a.tag) {
                    Ok(PlcType::Bool) => &[When::On, When::Off],
                    Ok(_) => &[When::Above, When::Below],
                    Err(_) => &[When::On, When::Off, When::Above, When::Below],
                };
                ComboBox::from_id_salt(("when", i)).width(80.0).selected_text(text(a.when)).show_ui(ui, |ui| {
                    for w in all {
                        ui.selectable_value(&mut a.when, *w, text(*w));
                    }
                });
                if a.when.compares() {
                    ui.add(DragValue::new(&mut a.limit).speed(1.0).max_decimals(6));
                    ui.add(DragValue::new(&mut a.deadband).speed(0.1).range(0.0..=f64::MAX).max_decimals(6));
                } else {
                    ui.weak("–");
                    ui.weak("–");
                }
                let mut seconds = a.delay_ms as f64 / 1000.0;
                if ui.add(DragValue::new(&mut seconds).speed(0.1).range(0.0..=86_400.0).max_decimals(1).suffix(" s")).changed() {
                    a.delay_ms = (seconds * 1000.0).round() as u32;
                }
                if ui.button("Delete").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    });
    if let Some((i, n)) = rename {
        app.project.alarms[i].name = n;
    }
    if let Some(i) = remove {
        app.project.alarms.remove(i);
    }
}
