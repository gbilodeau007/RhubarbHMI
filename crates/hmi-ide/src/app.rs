//! The window: menu, project tree, pages, properties and problems.

use crate::canvas::{self, Arrange, Canvas};
use crate::device::{self, Device, Task};
use crate::history::History;
use crate::import::{self, Import};
use crate::preview::Preview;
use crate::settings::Settings;
use crate::draw::add_fonts;
use crate::{props, scripts, tables, toolbox};
use egui::{Context, Event, Key, KeyboardShortcut, Modifiers, RichText, Ui};
use hmi_core::{EXTENSION, Place, Problem, Project, Screen, free_name};
use hmi_runtime::Values;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Screen(String),
    Tags,
    Connections,
    Scripts,
    Alarms,
    Settings,
}

/// What the properties panel shows of an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Properties,
    Events,
    Animations,
}

/// What waits for the answer about unsaved changes.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    New,
    Open(PathBuf),
    Pick,
    /// The project a panel sent.
    FromPanel(Box<Project>),
    Quit,
}

pub struct App {
    pub project: Project,
    pub path: Option<PathBuf>,
    saved: Project,
    history: History,
    pub page: Page,
    /// Names of the objects selected, in that order.
    pub selection: Vec<String>,
    pub canvas: Canvas,
    pub tab: Tab,
    /// The script that is open.
    pub script: usize,
    pub checker: scripts::Checker,
    toolbox_filter: String,
    pub tag_filter: String,
    pub problems: Vec<Problem>,
    checked: Option<Project>,
    pub status: String,
    /// This frame's change is an undo step of its own.
    pub step: bool,
    was_down: bool,
    pub import: Option<Import>,
    pub device: Device,
    pub preview: Option<Preview>,
    ask_live: bool,
    /// A preview that waits for the yes to run the scripts of a project from a file.
    ask_scripts: Option<Values>,
    trusted: bool,
    pending: Option<Pending>,
    error: Option<String>,
    allow_close: bool,
    title: String,
    /// OPC UA passwords, for this session only.
    pub passwords: BTreeMap<String, String>,
    pub settings: Settings,
    pub data: PathBuf,
    pub rt: tokio::runtime::Runtime,
}

pub fn data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))
    };
    base.unwrap_or_else(std::env::temp_dir).join("rhubarbhmi-studio")
}

/// What the window needs before its first pass.
pub fn set_up(ctx: &Context) {
    add_fonts(ctx);
    ctx.add_plugin(crate::keys::OneKeyAtATime::default());
}

const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const SAVE_AS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::S);
const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const NEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
const REDO_2: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);
const PREVIEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F5);

impl App {
    /// `data`: the folder for settings and certificates.
    pub fn new(ctx: &Context, data: PathBuf) -> App {
        set_up(ctx);
        let project = Project::new("New project");
        App {
            saved: project.clone(),
            history: History::new(&project),
            page: Page::Screen(project.start_screen.clone()),
            project,
            path: None,
            selection: Vec::new(),
            canvas: Canvas::default(),
            tab: Tab::Properties,
            script: 0,
            checker: Default::default(),
            toolbox_filter: String::new(),
            tag_filter: String::new(),
            problems: Vec::new(),
            checked: None,
            status: "Drag objects from the toolbox to the screen.".into(),
            step: false,
            was_down: false,
            import: None,
            device: Device::default(),
            preview: None,
            ask_live: false,
            ask_scripts: None,
            trusted: true,
            pending: None,
            error: None,
            allow_close: false,
            title: String::new(),
            passwords: BTreeMap::new(),
            settings: Settings::load(&data),
            data,
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("the system can start threads"),
        }
    }

    // ---- Files ------------------------------------------------------------------

    pub fn dirty(&self) -> bool {
        self.project != self.saved
    }

    fn load(&mut self, project: Project, path: Option<PathBuf>) {
        self.trusted = project.scripts.is_empty();
        self.script = 0;
        self.saved = project.clone();
        self.history = History::new(&project);
        self.page = Page::Screen(project.start_screen.clone());
        self.project = project;
        self.path = path;
        self.selection.clear();
        self.passwords.clear();
        self.import = None;
        self.canvas.zoom = None;
    }

    pub fn open_file(&mut self, path: &Path) {
        // One with problems too: they are listed, to be fixed here.
        match Project::load_unchecked(path) {
            Ok(p) => {
                self.status = format!("Opened {}", path.display());
                self.load(p, Some(path.into()));
                self.settings.add_recent(path);
                self.settings.save(&self.data);
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn save(&mut self) -> bool {
        match self.path.clone() {
            Some(p) => self.save_to(&p),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) -> bool {
        let name: String = self.project.name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '_' }).collect();
        let pick = rfd::FileDialog::new().add_filter("RhubarbHMI project", &[EXTENSION]).set_file_name(format!("{name}.{EXTENSION}"));
        match pick.save_file() {
            Some(mut p) => {
                if p.extension().is_none() {
                    p.set_extension(EXTENSION);
                }
                self.save_to(&p)
            }
            None => false,
        }
    }

    pub fn save_to(&mut self, path: &Path) -> bool {
        if let Err(e) = self.project.save(path) {
            self.error = Some(e);
            return false;
        }
        self.saved = self.project.clone();
        self.path = Some(path.into());
        self.settings.add_recent(path);
        self.settings.save(&self.data);
        self.status = format!("Saved {}", path.display());
        true
    }

    /// Does it, after asking about unsaved changes.
    fn request(&mut self, ctx: &Context, p: Pending) {
        if self.dirty() { self.pending = Some(p) } else { self.go(ctx, p) }
    }

    /// Opens a file that was double-clicked while Studio runs.
    pub fn request_open(&mut self, ctx: &Context, path: PathBuf) {
        self.request(ctx, Pending::Open(path));
    }

    /// Opens the project that a panel sent.
    pub fn open_from_panel(&mut self, ctx: &Context, project: Project) {
        self.request(ctx, Pending::FromPanel(Box::new(project)));
    }

    fn go(&mut self, ctx: &Context, p: Pending) {
        match p {
            Pending::New => self.load(Project::new("New project"), None),
            Pending::Open(path) => self.open_file(&path),
            Pending::Pick => {
                if let Some(path) = rfd::FileDialog::new().add_filter("RhubarbHMI project", &[EXTENSION]).pick_file() {
                    self.open_file(&path);
                }
            }
            Pending::FromPanel(p) => {
                self.status = format!("Opened \"{}\" from the panel. It is not saved on this computer yet.", p.name);
                self.load(*p, None);
                self.device.open = false;
            }
            Pending::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub fn pick_piproj(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter("RhubarbPi project", &["piproj"]).pick_file() {
            self.import_piproj(&path);
        }
    }

    pub fn import_piproj(&mut self, path: &Path) {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::read_to_string(path) {
            Ok(text) => self.import = Some(Import::from_file(&text, &file, self.first_connection())),
            Err(e) => self.error = Some(format!("cannot read {}: {e}", path.display())),
        }
    }

    pub fn import_from_server(&mut self) {
        self.import = Some(Import::from_server(self.first_connection()));
    }

    fn first_connection(&self) -> String {
        self.project.connections.first().map(|c| c.name.clone()).unwrap_or_default()
    }

    // ---- Editing ----------------------------------------------------------------

    /// The open screen's index.
    pub fn screen(&self) -> Option<usize> {
        match &self.page {
            Page::Screen(n) => self.project.screens.iter().position(|s| s.name == *n),
            _ => None,
        }
    }

    pub fn open(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.selection.clear();
        }
    }

    pub fn rename_screen(&mut self, from: &str, to: &str) {
        self.project.rename_screen(from, to);
        if self.page == Page::Screen(from.into()) {
            self.page = Page::Screen(to.into());
        }
    }

    pub fn arrange(&mut self, how: Arrange) {
        if let Some(i) = self.screen() {
            canvas::arrange(&mut self.project.screens[i], &self.selection, how);
            self.step = true;
        }
    }

    fn add_screen(&mut self, like: Option<usize>) {
        let base = like.map_or("Screen_1".to_string(), |i| self.project.screens[i].name.clone());
        let name = free_name(&base, |n| self.project.screen(n).is_some());
        let screen = match like {
            Some(i) => Screen { name: name.clone(), ..self.project.screens[i].clone() },
            None => Screen { name: name.clone(), ..Project::new("").screens.remove(0) },
        };
        self.project.screens.push(screen);
        self.open(Page::Screen(name));
        self.step = true;
    }

    fn undo(&mut self, redo: bool) {
        if redo { self.history.redo(&mut self.project) } else { self.history.undo(&mut self.project) }
    }

    /// The commands of the Edit menu, the context menu and the keyboard.
    fn edit(&mut self, ctx: &Context, e: Edit) {
        let Some(i) = self.screen() else { return };
        let s = &mut self.project.screens[i];
        match e {
            Edit::Copy | Edit::Cut => {
                if let Some(t) = canvas::copy(s, &self.selection) {
                    ctx.copy_text(t);
                    if e == Edit::Cut {
                        canvas::delete(s, &mut self.selection);
                    }
                }
            }
            Edit::Duplicate => {
                if let Some(t) = canvas::copy(s, &self.selection) {
                    canvas::paste(s, &mut self.selection, &t);
                }
            }
            Edit::Delete => canvas::delete(s, &mut self.selection),
            Edit::All => self.selection = s.objects.iter().map(|o| o.name.clone()).collect(),
            Edit::Front => canvas::restack(s, &self.selection, true),
            Edit::Back => canvas::restack(s, &self.selection, false),
        }
        self.step = true;
    }

    fn keys(&mut self, ctx: &Context) {
        let hit = |s: &KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(s));
        // The longer ones first: a shortcut also fits with more modifiers down.
        if hit(&SAVE_AS) {
            self.save_as();
        }
        if hit(&SAVE) {
            self.save();
        }
        if hit(&OPEN) {
            self.request(ctx, Pending::Pick);
        }
        if hit(&NEW) {
            self.request(ctx, Pending::New);
        }
        if hit(&PREVIEW) {
            self.start_preview(ctx, Values::Simulated);
        }
        // While typing, these belong to the text field.
        if ctx.text_edit_focused() {
            return;
        }
        if hit(&REDO_2) || hit(&REDO) {
            self.undo(true);
        }
        if hit(&UNDO) {
            self.undo(false);
        }
        if self.screen().is_none() {
            return;
        }
        let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::Delete) || key(Modifiers::NONE, Key::Backspace) {
            self.edit(ctx, Edit::Delete);
        }
        if key(Modifiers::COMMAND, Key::D) {
            self.edit(ctx, Edit::Duplicate);
        }
        if key(Modifiers::COMMAND, Key::A) {
            self.edit(ctx, Edit::All);
        }
        if key(Modifiers::NONE, Key::Escape) {
            self.selection.clear();
        }
        for e in ctx.input(|i| i.events.clone()) {
            match e {
                Event::Copy => self.edit(ctx, Edit::Copy),
                Event::Cut => self.edit(ctx, Edit::Cut),
                Event::Paste(t) => {
                    if let Some(i) = self.screen() {
                        self.step |= canvas::paste(&mut self.project.screens[i], &mut self.selection, &t);
                    }
                }
                _ => {}
            }
        }
    }

    // ---- Preview ----------------------------------------------------------------

    pub fn start_preview(&mut self, ctx: &Context, values: Values) {
        let mut problems = self.project.validate();
        problems.extend(self.checker.problems());
        if let Some(p) = problems.first() {
            self.status = format!("No preview: {} problems. The first: {p}", problems.len());
            return;
        }
        if !self.trusted && !self.project.scripts.is_empty() {
            self.ask_scripts = Some(values);
            return;
        }
        let (project, passwords) = (self.project.clone(), self.passwords.clone());
        match &mut self.preview {
            Some(p) => {
                // An open page loads the new screens by itself.
                if !p.watched() {
                    ctx.open_url(egui::OpenUrl::new_tab(&p.url));
                }
                p.update(&self.rt, project, values, passwords);
                self.status = "Preview updated".into();
            }
            None => match Preview::start(&self.rt, project, values, passwords, self.data.clone()) {
                Ok(p) => {
                    ctx.open_url(egui::OpenUrl::new_tab(&p.url));
                    self.status = format!("Preview at {}", p.url);
                    self.preview = Some(p);
                }
                Err(e) => self.error = Some(e),
            },
        }
    }

    /// Before the program ends.
    pub fn close(&mut self) {
        if let Some(p) = self.preview.take() {
            p.finish(&self.rt);
        }
    }

    // ---- The window -------------------------------------------------------------

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.step = false;
        // A dialog that asks something has the keyboard.
        if self.pending.is_none() && self.error.is_none() && !self.ask_live && self.ask_scripts.is_none() {
            self.keys(&ctx);
        }
        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if !self.problems.is_empty() {
            egui::Panel::bottom("problems").resizable(true).default_size(90.0).min_size(40.0).show(ui, |ui| self.problem_list(ui));
        }
        if let Some(p) = self.preview.as_ref().filter(|_| !self.project.scripts.is_empty()) {
            let lines = p.output();
            egui::Panel::bottom("output").resizable(true).default_size(110.0).min_size(50.0).show(ui, |ui| {
                ui.strong("Script output");
                egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                    lines.iter().for_each(|l| drop(ui.monospace(l)));
                });
            });
            ctx.request_repaint_after_secs(0.5);
        }
        egui::Panel::left("tree").resizable(true).default_size(210.0).min_size(170.0).show(ui, |ui| self.left(ui));
        if let Some(i) = self.screen() {
            egui::Panel::right("properties").resizable(true).default_size(300.0).min_size(260.0).show(ui, |ui| {
                props::show(ui, self, i);
            });
        }
        egui::CentralPanel::default().show(ui, |ui| match &self.page {
            Page::Screen(_) => self.screen_page(ui),
            Page::Tags => tables::tags(ui, self),
            Page::Connections => tables::connections(ui, self),
            Page::Scripts => scripts::show(ui, self),
            Page::Alarms => tables::alarms(ui, self),
            Page::Settings => tables::settings(ui, self),
        });
        if self.import.is_some() {
            import::show(&ctx, self);
        }
        if self.device.open {
            device::show(&ctx, self);
        }
        self.dialogs(&ctx);
        self.after(&ctx);
    }

    /// Undo steps, checks and the title, once all edits of the frame are made.
    fn after(&mut self, ctx: &Context) {
        // The page may be gone after an undo or a deletion.
        if matches!(self.page, Page::Screen(_)) && self.screen().is_none() {
            let first = self.project.screens.first().map(|s| Page::Screen(s.name.clone()));
            self.page = first.unwrap_or(Page::Settings);
            self.selection.clear();
        }
        if let Some(i) = self.screen() {
            let s = &self.project.screens[i];
            self.selection.retain(|n| s.object(n).is_some());
        }
        // While the mouse drags something, nothing is recorded: then it is one step.
        let down = ctx.input(|i| i.pointer.any_down()) || self.canvas.dragging();
        if !down {
            self.history.track(&self.project, ctx.input(|i| i.time), self.step || self.was_down);
        }
        self.was_down = down;
        let news = self.checker.update(ctx, &self.project.scripts);
        if news || self.checked.as_ref() != Some(&self.project) {
            self.problems = self.project.validate();
            self.problems.extend(self.checker.problems());
            self.checked = Some(self.project.clone());
        }
        let file = self.path.as_ref().and_then(|p| p.file_name()).map_or("not saved".into(), |f| f.to_string_lossy().into_owned());
        let title = format!("{}{} ({file}) - RhubarbHMI Studio", if self.dirty() { "● " } else { "" }, self.project.name);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let item = |ui: &mut Ui, on: bool, text: &str, key: Option<&KeyboardShortcut>| {
            let mut b = egui::Button::new(text);
            if let Some(k) = key {
                b = b.shortcut_text(ui.ctx().format_shortcut(k));
            }
            ui.add_enabled(on, b).clicked()
        };
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Project", |ui| {
                if item(ui, true, "New", Some(&NEW)) {
                    self.request(&ctx, Pending::New);
                }
                if item(ui, true, "Open…", Some(&OPEN)) {
                    self.request(&ctx, Pending::Pick);
                }
                let recent = self.settings.recent.clone();
                ui.add_enabled_ui(!recent.is_empty(), |ui| {
                    ui.menu_button("Open recent", |ui| {
                        for p in recent {
                            if ui.button(p.display().to_string()).clicked() {
                                self.request(&ctx, Pending::Open(p));
                            }
                        }
                    });
                });
                ui.separator();
                if item(ui, true, "Save", Some(&SAVE)) {
                    self.save();
                }
                if item(ui, true, "Save as…", Some(&SAVE_AS)) {
                    self.save_as();
                }
                ui.separator();
                if item(ui, true, "Quit", None) {
                    self.request(&ctx, Pending::Quit);
                }
            });
            ui.menu_button("Edit", |ui| {
                if item(ui, self.history.can_undo(), "Undo", Some(&UNDO)) {
                    self.undo(false);
                }
                if item(ui, self.history.can_redo(), "Redo", Some(&REDO)) {
                    self.undo(true);
                }
                ui.separator();
                self.edit_items(ui);
            });
            ui.separator();
            if ui.button("Save").clicked() {
                self.save();
            }
            if ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo")).clicked() {
                self.undo(false);
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo")).clicked() {
                self.undo(true);
            }
            ui.separator();
            let text = if self.preview.is_some() { "Update preview" } else { "Preview" };
            if ui.button(text).on_hover_text("Shows the screens in the web browser with made-up values (F5)").clicked() {
                self.start_preview(&ctx, Values::Simulated);
            }
            if ui.button("Preview with PLC").on_hover_text("The same, with the PLC's real values").clicked() {
                self.ask_live = true;
            }
            if self.preview.is_some()
                && ui.button("Stop preview").clicked()
                && let Some(p) = self.preview.take()
            {
                p.stop();
                self.status = "Preview stopped".into();
            }
            ui.separator();
            if ui.button("Download to panel…").clicked() {
                self.device.start(Task::Download);
            }
            ui.menu_button("Panel", |ui| {
                if ui.button("Open project from panel…").clicked() {
                    self.device.start(Task::Open);
                }
                if ui.button("Update runtime…").clicked() {
                    self.device.start(Task::Update);
                }
            });
        });
    }

    fn edit_items(&mut self, ui: &mut Ui) {
        let some = !self.selection.is_empty() && self.screen().is_some();
        for (e, text, key) in [
            (Edit::Cut, "Cut", "Ctrl+X"),
            (Edit::Copy, "Copy", "Ctrl+C"),
            (Edit::Duplicate, "Duplicate", "Ctrl+D"),
            (Edit::Delete, "Delete", "Del"),
            (Edit::Front, "Bring to front", ""),
            (Edit::Back, "Send to back", ""),
            (Edit::All, "Select all", "Ctrl+A"),
        ] {
            let on = some || (e == Edit::All && self.screen().is_some());
            let key = if cfg!(target_os = "macos") { key.replace("Ctrl+", "⌘") } else { key.into() };
            if ui.add_enabled(on, egui::Button::new(text).shortcut_text(key)).clicked() {
                let ctx = ui.ctx().clone();
                self.edit(&ctx, e);
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(match self.problems.len() {
                    0 => RichText::new("No problems").weak(),
                    n => RichText::new(if n == 1 { "1 problem".into() } else { format!("{n} problems") }).color(ui.visuals().error_fg_color),
                });
                if let Some(p) = &self.preview {
                    ui.label(match p.values {
                        Values::Simulated => "Preview: simulated values",
                        Values::Plc => "Preview: connected to the PLC",
                    });
                }
                if self.dirty() {
                    ui.weak("Unsaved changes");
                }
            });
        });
    }

    fn problem_list(&mut self, ui: &mut Ui) {
        let mut go = None;
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, height, self.problems.len(), |ui, rows| {
            for p in &self.problems[rows] {
                let text = RichText::new(p.to_string()).color(ui.visuals().error_fg_color);
                if ui.add(egui::Button::new(text).frame(false).truncate()).on_hover_text("Click to go there").clicked() {
                    go = Some(p.place.clone());
                }
            }
        });
        match go {
            Some(Place::Project) => self.open(Page::Settings),
            Some(Place::Connection(_)) => self.open(Page::Connections),
            Some(Place::Tag(n)) => {
                self.tag_filter = n;
                self.open(Page::Tags);
            }
            Some(Place::Script(n)) => {
                self.script = self.project.scripts.iter().position(|s| s.name == n).unwrap_or(0);
                self.open(Page::Scripts);
            }
            Some(Place::Alarm(_)) => self.open(Page::Alarms),
            Some(Place::Screen(s)) => self.open(Page::Screen(s)),
            Some(Place::Object { screen, object }) => {
                self.open(Page::Screen(screen));
                self.selection = vec![object];
            }
            None => {}
        }
    }

    fn left(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.strong(&self.project.name);
        for (page, name) in [(Page::Settings, "Settings"), (Page::Connections, "Connections"), (Page::Tags, "HMI tags"), (Page::Scripts, "Scripts"), (Page::Alarms, "Alarms")] {
            if ui.selectable_label(self.page == page, name).clicked() {
                self.open(page);
            }
        }
        ui.horizontal(|ui| {
            ui.label("Screens");
            if ui.small_button("Add screen").clicked() {
                self.add_screen(None);
            }
        });
        let (mut open, mut copy, mut remove) = (None, None, None);
        egui::ScrollArea::vertical().id_salt("screens").max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
            for (i, s) in self.project.screens.iter().enumerate() {
                let page = Page::Screen(s.name.clone());
                let start = if s.name == self.project.start_screen { "  (start)" } else { "" };
                let r = ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.selectable_label(self.page == page, format!("{}{start}", s.name))
                });
                let r = r.inner;
                if r.clicked() {
                    open = Some(page);
                }
                r.context_menu(|ui| {
                    if ui.button("Duplicate").clicked() {
                        copy = Some(i);
                    }
                    let last = self.project.screens.len() == 1;
                    if ui.add_enabled(!last, egui::Button::new("Delete")).on_disabled_hover_text("A project needs one").clicked() {
                        remove = Some(i);
                    }
                });
            }
        });
        if let Some(p) = open {
            self.open(p);
        }
        if copy.is_some() {
            self.add_screen(copy);
        }
        if let Some(i) = remove {
            let gone = self.project.screens.remove(i);
            if gone.name == self.project.start_screen {
                self.project.start_screen = self.project.screens[0].name.clone();
            }
            self.step = true;
        }
        if let Some(i) = self.screen() {
            ui.separator();
            ui.strong("Toolbox");
            egui::ScrollArea::vertical().id_salt("toolbox").auto_shrink([false, false]).show(ui, |ui| {
                if let Some(d) = toolbox::show(ui, &self.project, &mut self.toolbox_filter) {
                    self.canvas.add(&mut self.project, i, &mut self.selection, d, None);
                    self.step = true;
                }
            });
        }
    }

    fn screen_page(&mut self, ui: &mut Ui) {
        let Some(i) = self.screen() else { return };
        ui.horizontal(|ui| {
            ui.strong(&self.project.screens[i].name);
            ui.separator();
            ui.checkbox(&mut self.canvas.snap, "Snap to grid").on_hover_text("Hold Alt to place freely");
            ui.add_enabled(self.canvas.snap, egui::DragValue::new(&mut self.canvas.grid).range(2.0..=100.0).suffix(" px"));
            ui.separator();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                self.canvas.zoom = Some((self.canvas.shown_zoom / 1.25).max(0.1));
            }
            ui.label(format!("{:.0} %", self.canvas.shown_zoom * 100.0));
            if ui.button("+").on_hover_text("Zoom in (or Ctrl, on a Mac Command, and the mouse wheel)").clicked() {
                self.canvas.zoom = Some((self.canvas.shown_zoom * 1.25).min(8.0));
            }
            if ui.button("Fit").clicked() {
                self.canvas.zoom = None;
            }
            if ui.button("100 %").clicked() {
                self.canvas.zoom = Some(1.0);
            }
        });
        let r = self.canvas.show(ui, &mut self.project, i, &mut self.selection);
        if r.has_focus() {
            // Otherwise the arrows would move the focus to another widget.
            let keep = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, keep));
            self.canvas.arrows(ui, &mut self.project.screens[i], &self.selection);
        }
        r.context_menu(|ui| self.edit_items(ui));
    }

    fn dialogs(&mut self, ctx: &Context) {
        if let Some(e) = self.error.clone() {
            egui::Modal::new(egui::Id::unique("error")).show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.heading("That did not work");
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.label(e));
                if ui.button("Close").clicked() {
                    self.error = None;
                }
            });
        }
        if let Some(values) = self.ask_scripts {
            egui::Modal::new(egui::Id::unique("scripts")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Run this project's scripts?");
                ui.label("The preview runs its Python scripts on this computer, with your rights to files and the network. Go on only if you know where the project comes from.");
                ui.horizontal(|ui| {
                    if ui.button("Run them").clicked() {
                        (self.trusted, self.ask_scripts) = (true, None);
                        self.start_preview(ctx, values);
                    }
                    if ui.button("Cancel").clicked() {
                        self.ask_scripts = None;
                    }
                });
            });
        }
        if self.ask_live {
            egui::Modal::new(egui::Id::unique("live")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Preview with the PLC?");
                ui.label("Buttons and input fields in this preview write to the real PLC and can move the machine:");
                for c in &self.project.connections {
                    ui.monospace(format!("{}  {}", c.name, c.url));
                }
                ui.horizontal(|ui| {
                    if ui.button("Connect to the PLC").clicked() {
                        self.ask_live = false;
                        self.start_preview(ctx, Values::Plc);
                    }
                    if ui.button("Cancel").clicked() {
                        self.ask_live = false;
                    }
                });
            });
        }
        if let Some(p) = self.pending.clone() {
            egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
                ui.heading("Save your changes?");
                ui.label(format!("\"{}\" has changes that are not saved.", self.project.name));
                ui.horizontal(|ui| {
                    if ui.button("Save changes").clicked() {
                        self.pending = None;
                        if self.save() {
                            self.go(ctx, p.clone());
                        }
                    }
                    if ui.button("Discard them").clicked() {
                        self.pending = None;
                        self.go(ctx, p.clone());
                    }
                    if ui.button("Cancel").clicked() {
                        self.pending = None;
                    }
                });
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edit {
    Cut,
    Copy,
    Duplicate,
    Delete,
    All,
    Front,
    Back,
}
