//! The data model.

use crate::alarm::Alarm;
use crate::script::{Refers, Script, references, rename_in};
use pi_opcua::plc_types::PlcType;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The extension of project files.
pub const EXTENSION: &str = "hmiproj";

/// The format this version writes, and the newest it reads. 2 added scripts and
/// animations, 3 alarms and more objects.
pub const FORMAT_VERSION: u32 = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub name: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub panel: Panel,
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    pub start_screen: String,
    pub screens: Vec<Screen>,
    #[serde(default)]
    pub scripts: Vec<Script>,
    #[serde(default)]
    pub alarms: Vec<Alarm>,
}

/// The panel's size in pixels. The default is the 7" Raspberry Pi Touch Display 2
/// (720 x 1280) turned to landscape.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub width: u32,
    pub height: u32,
}

impl Default for Panel {
    fn default() -> Self {
        Panel { width: 1280, height: 720 }
    }
}

/// An OPC UA server to exchange values with.
///
/// The password is not here: the runtime keeps it in its own settings, so a project
/// file can be shared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub name: String,
    /// `opc.tcp://host:port/`
    pub url: String,
    #[serde(default)]
    pub security: Security,
    /// User name; anonymous when empty.
    #[serde(default)]
    pub user: String,
    /// Time between two reads of the tags.
    #[serde(default = "default_update_ms")]
    pub update_ms: u32,
}

fn default_update_ms() -> u32 {
    200
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    #[default]
    None,
    Sign,
    SignAndEncrypt,
}

/// An HMI tag: a name on the screens for a variable of the PLC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub connection: String,
    /// The variable's NodeId. For a RhubarbPi program: `ns=2;s=Tags.<name>`.
    pub node: String,
    pub data_type: PlcType,
    #[serde(default)]
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    pub name: String,
    #[serde(default = "default_background")]
    pub background: String,
    /// Drawn in this order: the last one is on top.
    #[serde(default)]
    pub objects: Vec<Object>,
    /// When a browser of someone who may operate shows the screen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_open: Vec<Action>,
}

fn default_background() -> String {
    "#e6e8ec".into()
}

/// An object on a screen. `x`, `y` is its top left corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    /// Unique on its screen.
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// A line goes from (x, y) to (x + width, y + height): both may be negative there.
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Animations::is_empty")]
    pub animations: Animations,
    #[serde(flatten)]
    pub kind: Kind,
}

/// How an object changes with tags. While one of the tags has no value, the object is
/// shown faded, as if it had no animations.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Appearance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// To the right, in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub move_x: Option<Motion>,
    /// Down, in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub move_y: Option<Motion>,
    /// Clockwise around the center, in degrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotate: Option<Motion>,
}

/// Colors and flashing by a tag's value: the first range that fits counts, outside of
/// all of them the object looks as drawn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub tag: String,
    pub ranges: Vec<Range>,
}

/// From `from` to `to`, both included. A Bool counts as 0 or 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Range {
    pub from: f64,
    pub to: f64,
    /// The surface; for a line and a text there is none.
    pub fill: Option<String>,
    /// The line, text or border; for a bar the bar itself.
    pub color: Option<String>,
    pub flash: bool,
}

impl Default for Range {
    fn default() -> Self {
        Range { from: 1.0, to: 1.0, fill: None, color: None, flash: false }
    }
}

/// Shows the object only while the value is from `from` to `to`, or only while it isn't.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visibility {
    pub tag: String,
    pub from: f64,
    pub to: f64,
    pub hide: bool,
}

impl Default for Visibility {
    fn default() -> Self {
        Visibility { tag: String::new(), from: 1.0, to: 1.0, hide: false }
    }
}

/// Moves by 0 at `from` up to `by` at `to`, and no further.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub tag: String,
    pub from: f64,
    pub to: f64,
    pub by: f64,
}

impl Default for Motion {
    fn default() -> Self {
        Motion { tag: String::new(), from: 0.0, to: 100.0, by: 100.0 }
    }
}

impl Animations {
    pub fn is_empty(&self) -> bool {
        *self == Animations::default()
    }

    pub fn motions(&self) -> impl Iterator<Item = &Motion> {
        [&self.move_x, &self.move_y, &self.rotate].into_iter().flatten()
    }

    /// Each tag with the range of values that makes a difference.
    pub fn tags(&self) -> Vec<(&str, (f64, f64))> {
        let mut out: Vec<(&str, (f64, f64))> = self.motions().map(|m| (m.tag.as_str(), (m.from, m.to))).collect();
        out.extend(self.visibility.iter().map(|v| (v.tag.as_str(), (v.from, v.to))));
        out.extend(self.appearance.iter().map(|a| {
            let low = a.ranges.iter().map(|r| r.from).reduce(f64::min).unwrap_or(0.0);
            let high = a.ranges.iter().map(|r| r.to).reduce(f64::max).unwrap_or(1.0);
            (a.tag.as_str(), (low, high))
        }));
        out
    }

    fn tags_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let motions = [&mut self.move_x, &mut self.move_y, &mut self.rotate].into_iter().flatten().map(|m| &mut m.tag);
        motions.chain(self.visibility.iter_mut().map(|v| &mut v.tag)).chain(self.appearance.iter_mut().map(|a| &mut a.tag))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Kind {
    Line(Line),
    Rectangle(Rectangle),
    Circle(Circle),
    Text(Text),
    Button(Button),
    IoField(IoField),
    Lamp(Lamp),
    Bar(Bar),
    Gauge(Gauge),
    Slider(Slider),
    Switch(Switch),
    Trend(Trend),
    AlarmList(AlarmList),
    AlarmIndicator(AlarmIndicator),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub color: String,
    pub thickness: f64,
}

impl Default for Line {
    fn default() -> Self {
        Line { color: "#1f2933".into(), thickness: 2.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rectangle {
    pub fill: String,
    pub border_color: String,
    pub border_width: f64,
    pub corner_radius: f64,
}

impl Default for Rectangle {
    fn default() -> Self {
        Rectangle { fill: "#ffffff".into(), border_color: "#7b8794".into(), border_width: 1.0, corner_radius: 0.0 }
    }
}

/// A circle, or an ellipse when width and height differ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Circle {
    pub fill: String,
    pub border_color: String,
    pub border_width: f64,
}

impl Default for Circle {
    fn default() -> Self {
        Circle { fill: "#ffffff".into(), border_color: "#7b8794".into(), border_width: 1.0 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    pub text: String,
    pub color: String,
    pub font_size: f64,
    pub bold: bool,
    pub align: Align,
}

impl Default for Text {
    fn default() -> Self {
        Text { text: "Text".into(), color: "#1f2933".into(), font_size: 24.0, bold: false, align: Align::Left }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Button {
    pub text: String,
    pub color: String,
    pub fill: String,
    pub font_size: f64,
    /// When the button goes down.
    pub on_press: Vec<Action>,
    /// When it comes up, wherever the finger is. The runtime also runs these if the
    /// browser goes away while the button is down, so a jog button can't stay on.
    pub on_release: Vec<Action>,
    /// When it comes up with the finger still on it.
    pub on_click: Vec<Action>,
}

impl Default for Button {
    fn default() -> Self {
        Button {
            text: "Button".into(),
            color: "#ffffff".into(),
            fill: "#3e4c59".into(),
            font_size: 24.0,
            on_press: vec![],
            on_release: vec![],
            on_click: vec![],
        }
    }
}

impl Button {
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.on_press.iter().chain(&self.on_release).chain(&self.on_click)
    }
}

/// What an event does (TIA Portal's system functions).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    SetBit { tag: String },
    ResetBit { tag: String },
    InvertBit { tag: String },
    /// The value is written as in the PLC: `12.5`, `16#FF`, `TRUE`, text.
    SetValue { tag: String, value: String },
    ChangeScreen { screen: String },
    /// Starts it; the next action doesn't wait for its end.
    RunScript { script: String },
    /// Leaves the HMI for the desktop of the panel's computer.
    ExitToDesktop,
}

impl Action {
    /// Whether it needs the right to operate: anything but looking at another screen.
    pub fn operates(&self) -> bool {
        !matches!(self, Action::ChangeScreen { .. })
    }

    /// The tag it writes, if it writes one.
    pub fn tag(&self) -> Option<&str> {
        match self {
            Action::SetBit { tag }
            | Action::ResetBit { tag }
            | Action::InvertBit { tag }
            | Action::SetValue { tag, .. } => Some(tag),
            Action::ChangeScreen { .. } | Action::RunScript { .. } | Action::ExitToDesktop => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IoMode {
    #[default]
    Output,
    InputOutput,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IoField {
    pub tag: String,
    pub mode: IoMode,
    /// Digits after the point, for Real and LReal.
    pub decimals: u8,
    pub unit: String,
    /// Limits for what can be typed.
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub color: String,
    pub fill: String,
    pub font_size: f64,
    pub align: Align,
}

impl Default for IoField {
    fn default() -> Self {
        IoField {
            tag: String::new(),
            mode: IoMode::Output,
            decimals: 1,
            unit: String::new(),
            min: None,
            max: None,
            color: "#1f2933".into(),
            fill: "#ffffff".into(),
            font_size: 24.0,
            align: Align::Right,
        }
    }
}

/// Shows a Bool, or whether a number is other than 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lamp {
    pub tag: String,
    pub on_color: String,
    pub off_color: String,
}

impl Default for Lamp {
    fn default() -> Self {
        Lamp { tag: String::new(), on_color: "#2ecc40".into(), off_color: "#6b7785".into() }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Up,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub tag: String,
    pub min: f64,
    pub max: f64,
    pub direction: Direction,
    pub color: String,
    pub background: String,
    /// Draw the scale beside the bar (inside the object's box).
    pub scale: bool,
}

impl Default for Bar {
    fn default() -> Self {
        Bar {
            tag: String::new(),
            min: 0.0,
            max: 100.0,
            direction: Direction::Up,
            color: "#0b7fab".into(),
            background: "#ffffff".into(),
            scale: true,
        }
    }
}

/// A round scale with a needle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gauge {
    pub tag: String,
    pub min: f64,
    pub max: f64,
    /// Digits after the point, for Real and LReal.
    pub decimals: u8,
    pub unit: String,
    /// The needle.
    pub color: String,
    pub background: String,
    /// Colored parts of the scale.
    pub zones: Vec<Zone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zone {
    pub from: f64,
    pub to: f64,
    pub color: String,
}

impl Default for Zone {
    fn default() -> Self {
        Zone { from: 80.0, to: 100.0, color: "#dc3c3d".into() }
    }
}

impl Default for Gauge {
    fn default() -> Self {
        Gauge {
            tag: String::new(),
            min: 0.0,
            max: 100.0,
            decimals: 1,
            unit: String::new(),
            color: "#1f2933".into(),
            background: "#ffffff".into(),
            zones: vec![],
        }
    }
}

/// Sets a number by dragging. It is written when the finger lets go.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slider {
    pub tag: String,
    pub min: f64,
    pub max: f64,
    /// Between two values it can be set to; 0: as fine as the screen allows.
    pub step: f64,
    pub direction: Direction,
    pub color: String,
    pub background: String,
    pub scale: bool,
}

impl Default for Slider {
    fn default() -> Self {
        Slider {
            tag: String::new(),
            min: 0.0,
            max: 100.0,
            step: 1.0,
            direction: Direction::Right,
            color: "#0b7fab".into(),
            background: "#cbd2d9".into(),
            scale: true,
        }
    }
}

/// Shows a Bool and switches it over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Switch {
    pub tag: String,
    pub on_text: String,
    pub off_text: String,
    pub on_color: String,
    pub off_color: String,
    /// The text.
    pub color: String,
    pub font_size: f64,
}

impl Default for Switch {
    fn default() -> Self {
        Switch {
            tag: String::new(),
            on_text: "On".into(),
            off_text: "Off".into(),
            on_color: "#207a3c".into(),
            off_color: "#6b7785".into(),
            color: "#1f2933".into(),
            font_size: 24.0,
        }
    }
}

/// Curves of numbers over time. The runtime records them from its start, also while
/// the screen is not shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trend {
    pub pens: Vec<Pen>,
    pub min: f64,
    pub max: f64,
    /// The time from the left to the right edge.
    pub seconds: u32,
    pub background: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pen {
    pub tag: String,
    pub color: String,
}

/// Told apart also by the color-blind when used in this order.
pub const PEN_COLORS: [&str; 8] =
    ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"];

/// The longest time a trend can show: a week.
pub const TREND_MAX_SECONDS: u32 = 7 * 24 * 3600;

impl Default for Trend {
    fn default() -> Self {
        Trend { pens: vec![], min: 0.0, max: 100.0, seconds: 60, background: "#ffffff".into() }
    }
}

impl Trend {
    /// Adds a curve in the first color not in use.
    pub fn add_pen(&mut self, tag: String) {
        let free = PEN_COLORS.iter().find(|c| !self.pens.iter().any(|p| p.color == **c));
        self.pens.push(Pen { tag, color: free.unwrap_or(&PEN_COLORS[0]).to_string() });
    }
}

/// The project's alarms: those that are there now, and what happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlarmList {
    pub font_size: f64,
    pub background: String,
}

impl Default for AlarmList {
    fn default() -> Self {
        AlarmList { font_size: 20.0, background: "#ffffff".into() }
    }
}

/// Shows how many alarms there are; flashes while one is not acknowledged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlarmIndicator {
    /// Opens this screen; none when empty.
    pub screen: String,
    pub font_size: f64,
}

impl Default for AlarmIndicator {
    fn default() -> Self {
        AlarmIndicator { screen: String::new(), font_size: 22.0 }
    }
}

impl Project {
    /// A project with one empty screen, and a connection to a RhubarbPi program on the
    /// same Raspberry Pi.
    pub fn new(name: &str) -> Project {
        Project {
            format_version: FORMAT_VERSION,
            name: name.into(),
            comment: String::new(),
            panel: Panel::default(),
            connections: vec![Connection {
                name: "PLC_1".into(),
                url: "opc.tcp://127.0.0.1:4840/".into(),
                security: Security::None,
                user: String::new(),
                update_ms: default_update_ms(),
            }],
            tags: Vec::new(),
            start_screen: "Screen_1".into(),
            screens: vec![Screen { name: "Screen_1".into(), background: default_background(), objects: Vec::new(), on_open: Vec::new() }],
            scripts: Vec::new(),
            alarms: Vec::new(),
        }
    }

    /// Reads a project from JSON and checks it. The error lists every problem found.
    pub fn from_json(text: &str) -> Result<Project, String> {
        let p = Project::unchecked(text)?;
        let problems = p.validate();
        if problems.is_empty() { Ok(p) } else { Err(problems.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n")) }
    }

    /// Reads a project that may be unfinished: for the IDE, which shows its problems.
    pub fn unchecked(text: &str) -> Result<Project, String> {
        // The version first: a newer format may not parse at all.
        #[derive(Deserialize)]
        struct Version {
            format_version: u32,
        }
        let v: Version = serde_json::from_str(text).map_err(|e| format!("not a RhubarbHMI project: {e}"))?;
        if v.format_version == 0 || v.format_version > FORMAT_VERSION {
            return Err(format!(
                "the project has format {}, this version reads up to {FORMAT_VERSION}: update RhubarbHMI",
                v.format_version
            ));
        }
        let mut p: Project = serde_json::from_str(text).map_err(|e| format!("cannot read the project: {e}"))?;
        p.format_version = FORMAT_VERSION;
        Ok(p)
    }

    pub fn load(path: &Path) -> Result<Project, String> {
        Project::from_json(&read(path)?)
    }

    /// Loads a project that may be unfinished.
    pub fn load_unchecked(path: &Path) -> Result<Project, String> {
        Project::unchecked(&read(path)?)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a project is always valid JSON")
    }

    /// Writes the project to a file, whole or not at all.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("hmiproj.tmp");
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut f, self.to_json().as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}: {e}", path.display())
        })
    }

    /// The same for equal projects: tells whether a panel runs this one.
    pub fn id(&self) -> String {
        // FNV-1a, which stays the same between versions and computers.
        let h = self.to_json().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        format!("{h:016x}")
    }

    pub fn screen(&self, name: &str) -> Option<&Screen> {
        self.screens.iter().find(|s| s.name == name)
    }

    pub fn tag_index(&self, name: &str) -> Option<usize> {
        self.tags.iter().position(|t| t.name == name)
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

impl Screen {
    pub fn object(&self, name: &str) -> Option<&Object> {
        self.objects.iter().find(|o| o.name == name)
    }
}

impl Kind {
    /// What the kind is called in object names and in the IDE.
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Line(_) => "Line",
            Kind::Rectangle(_) => "Rectangle",
            Kind::Circle(_) => "Circle",
            Kind::Text(_) => "Text",
            Kind::Button(_) => "Button",
            Kind::IoField(_) => "IO_field",
            Kind::Lamp(_) => "Lamp",
            Kind::Bar(_) => "Bar",
            Kind::Gauge(_) => "Gauge",
            Kind::Slider(_) => "Slider",
            Kind::Switch(_) => "Switch",
            Kind::Trend(_) => "Trend",
            Kind::AlarmList(_) => "Alarm_list",
            Kind::AlarmIndicator(_) => "Alarm_indicator",
        }
    }

    /// The tag whose value it shows. A trend has several: see [`Kind::tags`].
    pub fn tag(&self) -> Option<&String> {
        Some(match self {
            Kind::IoField(o) => &o.tag,
            Kind::Lamp(o) => &o.tag,
            Kind::Bar(o) => &o.tag,
            Kind::Gauge(o) => &o.tag,
            Kind::Slider(o) => &o.tag,
            Kind::Switch(o) => &o.tag,
            _ => return None,
        })
    }

    pub fn tag_mut(&mut self) -> Option<&mut String> {
        Some(match self {
            Kind::IoField(o) => &mut o.tag,
            Kind::Lamp(o) => &mut o.tag,
            Kind::Bar(o) => &mut o.tag,
            Kind::Gauge(o) => &mut o.tag,
            Kind::Slider(o) => &mut o.tag,
            Kind::Switch(o) => &mut o.tag,
            _ => return None,
        })
    }

    /// Every tag whose value it shows.
    pub fn tags(&self) -> Vec<&String> {
        match self {
            Kind::Trend(t) => t.pens.iter().map(|p| &p.tag).collect(),
            _ => self.tag().into_iter().collect(),
        }
    }

    fn tags_mut(&mut self) -> Vec<&mut String> {
        match self {
            Kind::Trend(t) => t.pens.iter_mut().map(|p| &mut p.tag).collect(),
            _ => self.tag_mut().into_iter().collect(),
        }
    }

    /// Whether the operator can change the tag with it.
    pub fn is_input(&self) -> bool {
        match self {
            Kind::IoField(f) => f.mode == IoMode::InputOutput,
            Kind::Slider(_) | Kind::Switch(_) => true,
            _ => false,
        }
    }

    pub fn colors(&self) -> Vec<&str> {
        match self {
            Kind::Line(o) => vec![&o.color],
            Kind::Rectangle(o) => vec![&o.fill, &o.border_color],
            Kind::Circle(o) => vec![&o.fill, &o.border_color],
            Kind::Text(o) => vec![&o.color],
            Kind::Button(o) => vec![&o.color, &o.fill],
            Kind::IoField(o) => vec![&o.color, &o.fill],
            Kind::Lamp(o) => vec![&o.on_color, &o.off_color],
            Kind::Bar(o) => vec![&o.color, &o.background],
            Kind::Gauge(o) => [&o.color, &o.background].into_iter().chain(o.zones.iter().map(|z| &z.color)).map(|c| c.as_str()).collect(),
            Kind::Slider(o) => vec![&o.color, &o.background],
            Kind::Switch(o) => vec![&o.on_color, &o.off_color, &o.color],
            Kind::Trend(o) => std::iter::once(&o.background).chain(o.pens.iter().map(|p| &p.color)).map(|c| c.as_str()).collect(),
            Kind::AlarmList(o) => vec![&o.background],
            Kind::AlarmIndicator(_) => vec![],
        }
    }

    fn actions_mut(&mut self) -> impl Iterator<Item = &mut Action> {
        let b = match self {
            Kind::Button(b) => Some(b),
            _ => None,
        };
        b.into_iter().flat_map(|b| b.on_press.iter_mut().chain(&mut b.on_release).chain(&mut b.on_click))
    }
}

impl Action {
    pub fn tag_mut(&mut self) -> Option<&mut String> {
        match self {
            Action::SetBit { tag }
            | Action::ResetBit { tag }
            | Action::InvertBit { tag }
            | Action::SetValue { tag, .. } => Some(tag),
            Action::ChangeScreen { .. } | Action::RunScript { .. } | Action::ExitToDesktop => None,
        }
    }
}

/// Renames, with everything that refers to the name.
impl Project {
    /// Every action: of the buttons and of the screens.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.screens.iter().flat_map(|s| {
            let buttons = s.objects.iter().filter_map(|o| match &o.kind {
                Kind::Button(b) => Some(b),
                _ => None,
            });
            s.on_open.iter().chain(buttons.flat_map(Button::actions))
        })
    }

    fn actions_mut(&mut self) -> impl Iterator<Item = &mut Action> {
        self.screens.iter_mut().flat_map(|s| s.on_open.iter_mut().chain(s.objects.iter_mut().flat_map(|o| o.kind.actions_mut())))
    }

    pub fn rename_tag(&mut self, from: &str, to: &str) {
        let set = |t: &mut String| {
            if t == from {
                *t = to.into();
            }
        };
        self.actions_mut().filter_map(Action::tag_mut).for_each(set);
        for o in self.screens.iter_mut().flat_map(|s| &mut s.objects) {
            o.kind.tags_mut().into_iter().chain(o.animations.tags_mut()).for_each(set);
        }
        for s in &mut self.scripts {
            s.on_change.iter_mut().for_each(set);
            s.code = rename_in(&s.code, Refers::Tag, from, to);
        }
        self.alarms.iter_mut().map(|a| &mut a.tag).for_each(set);
        self.tags.iter_mut().map(|t| &mut t.name).for_each(set);
    }

    pub fn rename_screen(&mut self, from: &str, to: &str) {
        for a in self.actions_mut() {
            if let Action::ChangeScreen { screen } = a
                && screen == from
            {
                *screen = to.into();
            }
        }
        for o in self.screens.iter_mut().flat_map(|s| &mut s.objects) {
            if let Kind::AlarmIndicator(a) = &mut o.kind
                && a.screen == from
            {
                a.screen = to.into();
            }
        }
        for s in &mut self.scripts {
            s.code = rename_in(&s.code, Refers::Screen, from, to);
        }
        if self.start_screen == from {
            self.start_screen = to.into();
        }
        self.screens.iter_mut().filter(|s| s.name == from).for_each(|s| s.name = to.into());
    }

    pub fn rename_script(&mut self, from: &str, to: &str) {
        for a in self.actions_mut() {
            if let Action::RunScript { script } = a
                && script == from
            {
                *script = to.into();
            }
        }
        self.scripts.iter_mut().filter(|s| s.name == from).for_each(|s| s.name = to.into());
    }

    pub fn rename_connection(&mut self, from: &str, to: &str) {
        self.tags.iter_mut().filter(|t| t.connection == from).for_each(|t| t.connection = to.into());
        self.connections.iter_mut().filter(|c| c.name == from).for_each(|c| c.name = to.into());
    }

    /// Whether a screen, a script or an alarm uses a tag.
    pub fn tag_used(&self, name: &str) -> bool {
        self.actions().any(|a| a.tag() == Some(name))
            || self.screens.iter().flat_map(|s| &s.objects).any(|o| {
                o.kind.tags().iter().any(|t| *t == name) || o.animations.tags().iter().any(|(t, _)| *t == name)
            })
            || self.alarms.iter().any(|a| a.tag == name)
            || self.scripts.iter().any(|s| {
                s.on_change.iter().any(|t| t == name)
                    || references(&s.code).iter().any(|r| r.what == Refers::Tag && r.name == name)
            })
    }

    /// Whether an action, an input object or a script writes a tag.
    pub fn tag_written(&self, name: &str) -> bool {
        self.actions().any(|a| a.tag() == Some(name))
            || self.screens.iter().flat_map(|s| &s.objects).any(|o| o.kind.is_input() && o.kind.tag().is_some_and(|t| t == name))
            || self.scripts.iter().flat_map(|s| references(&s.code)).any(|r| r.writes && r.name == name)
    }
}

/// A name not in `taken`: `base` itself, or with the next free number (`Button_2`).
pub fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    let stem = match base.rsplit_once('_') {
        Some((s, n)) if !s.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => s,
        _ => base,
    };
    (1..).map(|i| format!("{stem}_{i}")).find(|n| !taken(n)).expect("there is always a next number")
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` as red, green, blue and opacity.
pub fn parse_color(text: &str) -> Option<[u8; 4]> {
    let h = text.strip_prefix('#').filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let part = |i: usize| match h.len() {
        3 | 4 => u8::from_str_radix(h.get(i..i + 1)?, 16).ok().map(|x| x * 17),
        _ => u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok(),
    };
    match h.len() {
        3 | 6 => Some([part(0)?, part(1)?, part(2)?, 255]),
        4 | 8 => Some([part(0)?, part(1)?, part(2)?, part(3)?]),
        _ => None,
    }
}

pub fn color_text([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}
