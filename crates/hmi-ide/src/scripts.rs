//! The page for Python scripts, and their syntax check.

use crate::app::App;
use crate::jobs::{Job, finished};
use crate::widgets;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, DragValue, FontId, Margin, RichText, TextEdit, Ui, pos2, vec2};
use hmi_core::{Place, Problem, Script, free_name};
use hmi_runtime::scripts::{LIMIT, PYTHON, check};
use std::collections::BTreeMap;
use std::path::Path;

/// Typing goes on: the check waits for a pause this long.
const PAUSE: f64 = 0.6;

type Errors = BTreeMap<String, (usize, String)>;

/// Checks the scripts beside the window with the Python of this computer.
#[derive(Default)]
pub struct Checker {
    /// The scripts seen last, and when they changed.
    seen: Vec<Script>,
    changed: f64,
    /// What the job or the result is about.
    checked: Vec<Script>,
    job: Option<Job<Result<Errors, String>>>,
    pub errors: Errors,
    /// Why nothing can be checked.
    pub failure: Option<String>,
}

impl Checker {
    /// Once a frame. Returns true when there are new results.
    pub fn update(&mut self, ctx: &egui::Context, scripts: &[Script]) -> bool {
        let now = ctx.input(|i| i.time);
        let mut new = false;
        if let Some(r) = finished(&mut self.job) {
            (self.errors, self.failure) = match r.and_then(|r| r) {
                Ok(e) => (e, None),
                Err(e) => (Errors::new(), Some(e)),
            };
            new = true;
        }
        if self.seen != scripts {
            (self.seen, self.changed) = (scripts.to_vec(), now);
        }
        if self.job.is_none() && self.checked != self.seen {
            let left = self.changed + PAUSE - now;
            if left > 0.0 {
                ctx.request_repaint_after_secs(left as f32);
            } else {
                self.checked = self.seen.clone();
                let scripts = self.checked.clone();
                self.job = Some(Job::thread(ctx, move || {
                    if scripts.is_empty() { Ok(Errors::new()) } else { check(Path::new(PYTHON), &scripts) }
                }));
            }
        }
        new
    }

    pub fn problems(&self) -> Vec<Problem> {
        let problem = |(name, (line, text)): (&String, &(usize, String))| Problem { place: Place::Script(name.clone()), text: format!("line {line}: {text}") };
        self.errors.iter().map(problem).collect()
    }
}

const NEW: &str = "# Runs when a button or screen starts it, or as set above.\n";

const HELP: &[(&str, &str)] = &[
    ("tags[\"Speed\"]", "The tag's value; an error if the PLC doesn't deliver one"),
    ("tags.get(\"Speed\", 0)", "The value, or 0 if there is none"),
    ("tags[\"Speed\"] = 50", "Writes it to the PLC; an error if that fails"),
    ("show_screen(\"Main\")", "Changes the screen, for whoever used the button; otherwise on the panel"),
    ("message(\"Done\")", "Shows a text for 5 seconds"),
    ("shared[\"count\"] = 1", "Keeps a value for the next run and for other scripts, until the runtime restarts"),
    ("event.kind", "press, release, click, open, change, timer or start"),
    ("event.object, event.screen", "The button and the screen it comes from"),
    ("event.tag, event.value", "The tag that changed, and its value"),
    ("print(\"text\")", "Goes to the output below in a preview, and to the runtime's log"),
];

pub fn show(ui: &mut Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.heading("Scripts");
        ui.add_space(12.0);
        if ui.button("Add script").clicked() {
            let name = free_name("Script_1", |n| app.project.scripts.iter().any(|s| s.name == n));
            app.project.scripts.push(Script { name, code: NEW.into(), ..Default::default() });
            app.script = app.project.scripts.len() - 1;
            app.step = true;
        }
    });
    ui.separator();
    if app.project.scripts.is_empty() {
        ui.label("No scripts yet. A script is a piece of Python that a button, a screen, a tag's change or the time starts.");
        return;
    }
    app.script = app.script.min(app.project.scripts.len() - 1);
    egui::Panel::left("script_list").resizable(true).default_size(150.0).min_size(100.0).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, s) in app.project.scripts.iter().enumerate() {
                let wrong = app.checker.errors.contains_key(&s.name);
                let text = if wrong { format!("{}  (error)", s.name) } else { s.name.clone() };
                if ui.selectable_label(app.script == i, text).clicked() {
                    app.script = i;
                }
            }
        });
    });
    egui::Panel::right("script_help").resizable(true).default_size(260.0).min_size(120.0).show(ui, help);
    egui::CentralPanel::default().show(ui, |ui| script(ui, app));
}

fn help(ui: &mut Ui) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.strong("In a script");
        for (code, text) in HELP {
            ui.add_space(4.0);
            ui.monospace(*code);
            ui.weak(*text);
        }
        ui.add_space(8.0);
        ui.weak(format!(
            "Scripts run one after the other, each for at most {} seconds. For a button that is held to move something, use Set bit and Reset bit, not a script.",
            LIMIT.as_secs()
        ));
    });
}

fn script(ui: &mut Ui, app: &mut App) {
    let i = app.script;
    let current = app.project.scripts[i].name.clone();
    let mut remove = false;
    let (mut rename, mut insert) = (None, None);
    ui.horizontal(|ui| {
        ui.label("Name");
        rename = widgets::name(ui, ("script", i), &current, 170.0, |n| app.project.scripts.iter().any(|s| s.name == n)).1;
        ui.menu_button("Insert tag", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for t in &app.project.tags {
                    if ui.button(format!("{}  ({})", t.name, t.data_type)).clicked() {
                        insert = Some(format!("tags[{}]", serde_json::json!(t.name)));
                    }
                }
            });
        });
        remove = ui.button("Delete").clicked();
    });
    let project = app.project.clone();
    let s = &mut app.project.scripts[i];
    ui.horizontal_wrapped(|ui| {
        ui.label("Runs by itself:");
        ui.checkbox(&mut s.on_start, "at the start");
        ui.separator();
        let mut timed = s.every_ms.is_some();
        if ui.checkbox(&mut timed, "every").changed() {
            s.every_ms = timed.then_some(1000);
        }
        if let Some(ms) = &mut s.every_ms {
            let mut seconds = *ms as f64 / 1000.0;
            if ui.add(DragValue::new(&mut seconds).range(0.1..=86_400.0).speed(0.1).max_decimals(1).suffix(" s")).changed() {
                *ms = (seconds * 1000.0).round() as u32;
            }
        }
        ui.separator();
        ui.label("when these change:");
        let mut drop_tag = None;
        for (k, t) in s.on_change.iter().enumerate() {
            let known = project.tag_index(t).is_some();
            let text = RichText::new(format!("{t}  ×"));
            let text = if known { text } else { text.color(ui.visuals().error_fg_color) };
            if ui.button(text).on_hover_text("Click to take it off").clicked() {
                drop_tag = Some(k);
            }
        }
        if let Some(k) = drop_tag {
            s.on_change.remove(k);
        }
        let mut add = None;
        ui.menu_button("Add tag", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for t in project.tags.iter().filter(|t| !s.on_change.contains(&t.name)) {
                    if ui.button(&t.name).clicked() {
                        add = Some(t.name.clone());
                    }
                }
            });
        });
        s.on_change.extend(add);
    });
    let error = app.checker.errors.get(&current).cloned();
    if let Some((line, text)) = &error {
        ui.colored_label(ui.visuals().error_fg_color, format!("Line {line}: {text}"));
    }
    if let Some(f) = &app.checker.failure {
        ui.weak(format!("The syntax can't be checked, and a preview can't run scripts, without Python on this computer ({f})."));
    }
    editor(ui, i, &mut s.code, error.map(|(line, _)| line), insert);
    if let Some(n) = rename {
        app.project.rename_script(&current, &n);
    }
    if remove {
        app.project.scripts.remove(i);
        app.step = true;
    }
}

fn editor(ui: &mut Ui, script: usize, code: &mut String, error: Option<usize>, insert: Option<String>) {
    const GUTTER: i8 = 44;
    let id = egui::Id::unique(("script_code", script));
    if let Some(text) = insert {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let end = code.chars().count();
        let at = state.cursor.char_range().map_or(end, |r| usize::from(r.primary.index).min(end));
        let byte = code.char_indices().nth(at).map_or(code.len(), |(b, _)| b);
        code.insert_str(byte, &text);
        let after = egui::text::CCursor::new(at + text.chars().count());
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(after)));
        state.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
        let job = highlight(text.as_str(), &font, dark);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let size = ui.available_size();
        let out = TextEdit::multiline(code)
            .id(id)
            .code_editor()
            .margin(Margin { left: GUTTER, right: 4, top: 4, bottom: 4 })
            .desired_width(f32::INFINITY)
            .min_size(vec2(0.0, size.y - 8.0))
            .layouter(&mut layout)
            .show(ui);
        for (n, row) in out.galley.rows.iter().enumerate() {
            let y = out.galley_pos.y + row.pos.y;
            let at = pos2(out.galley_pos.x - 10.0, y);
            let color = if error == Some(n + 1) { ui.visuals().error_fg_color } else { ui.visuals().weak_text_color() };
            ui.painter().text(at, egui::Align2::RIGHT_TOP, n + 1, font_of(ui), color);
        }
    });
}

fn font_of(ui: &Ui) -> FontId {
    egui::TextStyle::Monospace.resolve(ui.style())
}

const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else",
    "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise",
    "return", "try", "while", "with", "yield",
];
const OURS: &[&str] = &["tags", "shared", "event", "show_screen", "message", "HmiError"];

/// The end of the piece of Python that `text` begins with, and its color.
fn token(text: &str, dark: bool) -> (usize, Option<Color32>) {
    let pick = |d: u32, l: u32| {
        let c = if dark { d } else { l };
        Some(Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
    };
    let first = text.chars().next().unwrap_or(' ');
    let run = |f: fn(char) -> bool| text.find(|c| !f(c)).unwrap_or(text.len());
    match first {
        '#' => (text.find('\n').unwrap_or(text.len()), pick(0x7f9f7f, 0x4f7a4f)),
        '"' | '\'' => {
            let long: String = std::iter::repeat_n(first, 3).collect();
            let quote = if text.starts_with(&long) { long } else { first.to_string() };
            let mut rest = quote.len();
            while rest < text.len() && !text[rest..].starts_with(&quote) {
                let c = text[rest..].chars().next().unwrap_or(' ');
                // A plain string ends with its line at the latest.
                if c == '\n' && quote.len() == 1 {
                    return (rest, pick(0xd9a074, 0xa04a10));
                }
                rest += c.len_utf8();
                if c == '\\' {
                    rest += text[rest..].chars().next().map_or(0, char::len_utf8);
                }
            }
            ((rest + quote.len()).min(text.len()), pick(0xd9a074, 0xa04a10))
        }
        c if c.is_ascii_digit() => (run(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_'), pick(0xb5cea8, 0x2f6f4f)),
        c if c.is_alphabetic() || c == '_' => {
            let end = run(|c| c.is_alphanumeric() || c == '_');
            let word = &text[..end];
            let color = if KEYWORDS.contains(&word) {
                pick(0x6cb6ff, 0x0550ae)
            } else if OURS.contains(&word) {
                pick(0x5ed3c8, 0x0b7a75)
            } else {
                None
            };
            (end, color)
        }
        c => (c.len_utf8(), None),
    }
}

fn highlight(code: &str, font: &FontId, dark: bool) -> LayoutJob {
    let plain = if dark { Color32::from_gray(215) } else { Color32::from_gray(30) };
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut rest = code;
    while !rest.is_empty() {
        let (end, color) = token(rest, dark);
        job.append(&rest[..end], 0.0, TextFormat::simple(font.clone(), color.unwrap_or(plain)));
        rest = &rest[end..];
    }
    if code.is_empty() {
        job.append("", 0.0, TextFormat::simple(font.clone(), plain));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighting_loses_nothing() {
        for code in ["", "x = 'a\\'b' # é\n\"\"\"long\n'''\"\"\"\ntags[\"ü", "'open\nif 0x1F: pass\\", "'\\", "\"\"\"never ends é"] {
            assert_eq!(highlight(code, &FontId::monospace(12.0), true).text, code);
        }
        assert_eq!(token("'a\\'b' + 1", true).0, 6);
        assert_eq!(token("'open\nx", true).0, 5);
    }
}
