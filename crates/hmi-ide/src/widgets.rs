//! Small input widgets.

use egui::{Response, TextEdit, Ui};
use hmi_core::{PlcType, Project};

/// Edits a name. Returns the new one whenever the text is a valid name, so that
/// references can follow; text that isn't stays in the field only.
pub fn name(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, current: &str, width: f32, taken: impl Fn(&str) -> bool) -> (Response, Option<String>) {
    let id = ui.make_persistent_id(salt);
    let mut text = match ui.data(|d| d.get_temp::<String>(id)) {
        Some(t) if ui.memory(|m| m.has_focus(id)) => t,
        _ => current.to_string(),
    };
    let bad = |t: &str| {
        let t = t.trim();
        if t.is_empty() {
            Some("A name is needed")
        } else if t != current && taken(t) {
            Some("This name is taken")
        } else {
            None
        }
    };
    let mut edit = TextEdit::singleline(&mut text).id(id).desired_width(width);
    let problem = bad(ui.data(|d| d.get_temp::<String>(id)).filter(|_| ui.memory(|m| m.has_focus(id))).as_deref().unwrap_or(current));
    if problem.is_some() {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let r = ui.add(edit);
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    let new = (r.changed() && bad(&text).is_none() && text.trim() != current).then(|| text.trim().to_string());
    let r = match problem {
        Some(p) => r.on_hover_text(p),
        None => r,
    };
    (r, new)
}

pub fn color(ui: &mut Ui, value: &mut String) {
    ui.horizontal(|ui| {
        let mut c = hmi_core::parse_color(value).unwrap_or([128, 128, 128, 255]);
        if ui.color_edit_button_srgba_unmultiplied(&mut c).changed() {
            *value = hmi_core::color_text(c);
        }
        let bad = hmi_core::parse_color(value).is_none();
        let ink = bad.then(|| ui.visuals().error_fg_color);
        ui.add(TextEdit::singleline(value).desired_width(80.0).text_color_opt(ink));
    });
}

/// Picks a tag that `fits`, from a list that can be searched.
pub fn tag(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, value: &mut String, project: &Project, fits: fn(PlcType) -> bool) -> Response {
    let known = project.tags.iter().any(|t| t.name == *value && fits(t.data_type));
    let mut shown = egui::RichText::new(if value.is_empty() { "(no tag)" } else { value.as_str() });
    if !known {
        shown = shown.color(ui.visuals().error_fg_color);
    }
    let id = ui.make_persistent_id(&salt);
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(170.0)
        .height(300.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let mut find: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
            ui.add(TextEdit::singleline(&mut find).hint_text("Find a tag").desired_width(f32::INFINITY));
            let lower = find.to_lowercase();
            let mut any = false;
            for t in project.tags.iter().filter(|t| fits(t.data_type) && t.name.to_lowercase().contains(&lower)) {
                any = true;
                if ui.selectable_label(t.name == *value, format!("{}  ({})", t.name, t.data_type)).clicked() {
                    *value = t.name.clone();
                    find.clear();
                    ui.close();
                }
            }
            if !any {
                ui.weak("No tag of a type that fits");
            }
            ui.data_mut(|d| d.insert_temp(id, find));
        })
        .response
}
