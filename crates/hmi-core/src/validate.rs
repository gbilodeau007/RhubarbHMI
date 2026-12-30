//! Checks a project before it runs.

use crate::project::*;
use crate::script::{Refers, references};
use pi_opcua::client::parse_node_id;
use pi_opcua::plc_types::PlcType;
use std::collections::HashSet;
use std::fmt;

/// Where a problem is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Project,
    Connection(String),
    Tag(String),
    Screen(String),
    Object { screen: String, object: String },
    Script(String),
    Alarm(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub place: Place,
    pub text: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.place {
            Place::Project => write!(f, "Project: "),
            Place::Connection(n) => write!(f, "Connection {n}: "),
            Place::Tag(n) => write!(f, "Tag {n}: "),
            Place::Screen(n) => write!(f, "Screen {n}: "),
            Place::Script(n) => write!(f, "Script {n}: "),
            Place::Alarm(n) => write!(f, "Alarm {n}: "),
            Place::Object { screen, object } => write!(f, "Screen {screen}, {object}: "),
        }?;
        f.write_str(&self.text)
    }
}

impl Project {
    /// Every problem found; empty when the project can run.
    pub fn validate(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut add = |place: &Place, text: String| out.push(Problem { place: place.clone(), text });
        if self.panel.width == 0 || self.panel.height == 0 {
            add(&Place::Project, "the panel's width and height must be more than 0".into());
        }
        if self.screen(&self.start_screen).is_none() {
            add(&Place::Project, format!("there is no screen '{}' to start with", self.start_screen));
        }
        let mut seen = HashSet::new();
        for c in &self.connections {
            let at = Place::Connection(c.name.clone());
            unique(&mut seen, &c.name).into_iter().for_each(|e| add(&at, e));
            if !c.url.starts_with("opc.tcp://") {
                add(&at, "the URL must start with opc.tcp://".into());
            }
            if c.update_ms < 50 {
                add(&at, "the update time must be 50 ms or more".into());
            }
        }
        seen.clear();
        for t in &self.tags {
            let at = Place::Tag(t.name.clone());
            unique(&mut seen, &t.name).into_iter().for_each(|e| add(&at, e));
            if !self.connections.iter().any(|c| c.name == t.connection) {
                add(&at, format!("there is no connection '{}'", t.connection));
            }
            if let Err(e) = parse_node_id(&t.node, 2) {
                add(&at, e.to_string());
            }
        }
        seen.clear();
        for s in &self.screens {
            let at = Place::Screen(s.name.clone());
            unique(&mut seen, &s.name).into_iter().for_each(|e| add(&at, e));
            check_color(&s.background).into_iter().for_each(|e| add(&at, e));
            for a in &s.on_open {
                match a {
                    Action::ChangeScreen { .. } => add(&at, "opening a screen can't change to another one".into()),
                    // The panel would never show it
                    Action::ExitToDesktop => add(&at, "opening a screen can't exit to the desktop".into()),
                    a => self.check_action(a).err().into_iter().for_each(|e| add(&at, e)),
                }
            }
            let mut names = HashSet::new();
            for o in &s.objects {
                let at = Place::Object { screen: s.name.clone(), object: o.name.clone() };
                unique(&mut names, &o.name).into_iter().for_each(|e| add(&at, e));
                self.check_object(o).into_iter().for_each(|e| add(&at, e));
                self.check_animations(&o.animations).into_iter().for_each(|e| add(&at, e));
            }
        }
        seen.clear();
        for s in &self.scripts {
            let at = Place::Script(s.name.clone());
            unique(&mut seen, &s.name).into_iter().for_each(|e| add(&at, e));
            if s.every_ms.is_some_and(|ms| ms < 100) {
                add(&at, "the time between two runs must be 100 ms or more".into());
            }
            for t in &s.on_change {
                self.tag_type(t).err().into_iter().for_each(|e| add(&at, e));
            }
            for r in references(&s.code) {
                let known = match r.what {
                    Refers::Tag => self.tag_index(&r.name).is_some(),
                    Refers::Screen => self.screen(&r.name).is_some(),
                };
                if !known {
                    let what = if r.what == Refers::Tag { "tag" } else { "screen" };
                    add(&at, format!("line {}: there is no {what} '{}'", r.line, r.name));
                }
            }
        }
        seen.clear();
        for a in &self.alarms {
            let at = Place::Alarm(a.name.clone());
            unique(&mut seen, &a.name).into_iter().for_each(|e| add(&at, e));
            if a.text.trim().is_empty() {
                add(&at, "it has no text".into());
            }
            match self.tag_type(&a.tag) {
                Err(e) => add(&at, e),
                Ok(t) if a.when.compares() && !t.is_numeric() => add(&at, format!("'{}' is a {t}: a limit needs a number", a.tag)),
                Ok(t) if !a.when.compares() && t != PlcType::Bool => add(&at, format!("'{}' is a {t}: on and off need a Bool", a.tag)),
                Ok(_) => {}
            }
            if a.deadband < 0.0 {
                add(&at, "the deadband must be 0 or more".into());
            }
        }
        out
    }

    pub fn tag_type(&self, name: &str) -> Result<PlcType, String> {
        match self.tags.iter().find(|t| t.name == name) {
            Some(t) => Ok(t.data_type),
            None if name.is_empty() => Err("no tag is set".into()),
            None => Err(format!("there is no tag '{name}'")),
        }
    }

    fn check_object(&self, o: &Object) -> Vec<String> {
        let mut out: Vec<String> = o.kind.colors().into_iter().filter_map(check_color).collect();
        if !matches!(o.kind, Kind::Line(_)) && (o.width <= 0.0 || o.height <= 0.0) {
            out.push("the width and height must be more than 0".into());
        }
        match &o.kind {
            Kind::Line(_) | Kind::Rectangle(_) | Kind::Circle(_) | Kind::Text(_) => {}
            Kind::Button(b) => out.extend(b.actions().filter_map(|a| self.check_action(a).err())),
            Kind::IoField(f) => match self.tag_type(&f.tag) {
                Err(e) => out.push(e),
                Ok(_) if matches!((f.min, f.max), (Some(a), Some(b)) if a > b) => {
                    out.push("min is more than max".into());
                }
                Ok(_) => {}
            },
            Kind::Lamp(l) => match self.tag_type(&l.tag) {
                Err(e) => out.push(e),
                Ok(PlcType::String) => out.push(format!("'{}' is a String: a lamp needs a Bool or a number", l.tag)),
                Ok(_) => {}
            },
            Kind::Bar(b) => out.extend(self.check_scale("a bar", &b.tag, b.min, b.max)),
            Kind::Gauge(g) => {
                out.extend(self.check_scale("a gauge", &g.tag, g.min, g.max));
                if g.zones.iter().any(|z| z.from >= z.to) {
                    out.push("a zone's 'from' must be less than its 'to'".into());
                }
            }
            Kind::Slider(s) => {
                out.extend(self.check_scale("a slider", &s.tag, s.min, s.max));
                if s.step < 0.0 || s.step > s.max - s.min {
                    out.push("the step must be from 0 to the slider's range".into());
                }
                let whole = self.tag_type(&s.tag).is_ok_and(|t| !matches!(t, PlcType::Real | PlcType::LReal));
                if whole && [s.min, s.max, s.step].iter().any(|x| x.fract() != 0.0) {
                    out.push(format!("'{}' takes whole numbers: so must min, max and step be", s.tag));
                }
            }
            Kind::Switch(s) => match self.tag_type(&s.tag) {
                Err(e) => out.push(e),
                Ok(PlcType::Bool) => {}
                Ok(t) => out.push(format!("'{}' is a {t}: a switch needs a Bool", s.tag)),
            },
            Kind::Trend(t) => {
                match t.pens.len() {
                    0 => out.push("it has no curves".into()),
                    n if n > PEN_COLORS.len() => out.push(format!("it has more than {} curves", PEN_COLORS.len())),
                    _ => {}
                }
                for p in &t.pens {
                    match self.tag_type(&p.tag) {
                        Err(e) => out.push(e),
                        Ok(PlcType::String) => out.push(format!("'{}' is a String: a trend needs a Bool or a number", p.tag)),
                        Ok(_) => {}
                    }
                }
                if t.min >= t.max {
                    out.push("min must be less than max".into());
                }
                if !(10..=TREND_MAX_SECONDS).contains(&t.seconds) {
                    out.push("the time must be from 10 seconds to 7 days".into());
                }
            }
            Kind::AlarmList(_) => {}
            Kind::AlarmIndicator(a) => {
                if !a.screen.is_empty() && self.screen(&a.screen).is_none() {
                    out.push(format!("there is no screen '{}'", a.screen));
                }
            }
        }
        out
    }

    fn check_scale(&self, what: &str, tag: &str, min: f64, max: f64) -> Vec<String> {
        let mut out = Vec::new();
        match self.tag_type(tag) {
            Err(e) => out.push(e),
            Ok(t) if !t.is_numeric() => out.push(format!("'{tag}' is a {t}: {what} needs a number")),
            Ok(_) => {}
        }
        if min >= max {
            out.push("min must be less than max".into());
        }
        out
    }

    fn check_animations(&self, a: &Animations) -> Vec<String> {
        let mut out = Vec::new();
        for (tag, _) in a.tags() {
            match self.tag_type(tag) {
                Err(e) => out.push(format!("animation: {e}")),
                Ok(PlcType::String) => out.push(format!("animation: '{tag}' is a String: it needs a Bool or a number")),
                Ok(_) => {}
            }
        }
        if a.motions().any(|m| m.from == m.to) {
            out.push("animation: a movement needs two different values".into());
        }
        if a.visibility.iter().any(|v| v.from > v.to) {
            out.push("animation: 'from' is more than 'to'".into());
        }
        for r in a.appearance.iter().flat_map(|a| &a.ranges) {
            if r.from > r.to {
                out.push("animation: 'from' is more than 'to'".into());
            }
            out.extend(r.fill.iter().chain(&r.color).filter_map(|c| check_color(c)));
        }
        out
    }

    fn check_action(&self, a: &Action) -> Result<(), String> {
        match a {
            Action::SetBit { tag } | Action::ResetBit { tag } | Action::InvertBit { tag } => match self.tag_type(tag)? {
                PlcType::Bool => Ok(()),
                t => Err(format!("'{tag}' is a {t}: this function needs a Bool")),
            },
            Action::SetValue { tag, value } => self.tag_type(tag)?.parse_value(value).map(|_| ()),
            Action::ChangeScreen { screen } if self.screen(screen).is_none() => {
                Err(if screen.is_empty() { "no screen is set".into() } else { format!("there is no screen '{screen}'") })
            }
            Action::ChangeScreen { .. } | Action::ExitToDesktop => Ok(()),
            Action::RunScript { script } if !self.scripts.iter().any(|s| s.name == *script) => {
                Err(if script.is_empty() { "no script is set".into() } else { format!("there is no script '{script}'") })
            }
            Action::RunScript { .. } => Ok(()),
        }
    }
}

fn unique<'a>(seen: &mut HashSet<&'a str>, name: &'a str) -> Option<String> {
    if name.trim().is_empty() {
        Some("the name is empty".into())
    } else if !seen.insert(name) {
        Some("the name is used twice".into())
    } else {
        None
    }
}

fn check_color(c: &str) -> Option<String> {
    parse_color(c).is_none().then(|| format!("'{c}' is not a color like #1f2933"))
}

#[cfg(test)]
mod tests {
    use crate::*;

    const DEMO: &str = include_str!("../../../examples/Simulator_demo.hmiproj");

    #[test]
    fn demo_loads_and_round_trips() {
        let p = Project::from_json(DEMO).unwrap();
        let again = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(p.to_json(), again.to_json());
    }

    #[test]
    fn an_unfinished_project_can_be_read() {
        let mut p = Project::from_json(DEMO).unwrap();
        let lamp = Object { name: "New_lamp".into(), x: 0.0, y: 0.0, width: 40.0, height: 40.0, animations: Default::default(), kind: Kind::Lamp(Default::default()) };
        p.screens[0].objects.push(lamp);
        let text = p.to_json();
        assert!(Project::from_json(&text).unwrap_err().contains("New_lamp: no tag is set"));
        assert_eq!(Project::unchecked(&text).unwrap(), p);
        assert!(Project::unchecked("{}").is_err());
    }

    #[test]
    fn a_newer_format_is_refused() {
        let e = Project::from_json(r#"{"format_version": 99, "anything": 1}"#).unwrap_err();
        assert!(e.contains("format 99"), "{e}");
    }

    #[test]
    fn every_problem_is_listed() {
        let e = Project::from_json(
            r#"{"format_version":1,"name":"x","start_screen":"Nope",
            "connections":[{"name":"PLC","url":"http://x"}],
            "tags":[{"name":"R","connection":"PLC","node":"ns=2;s=R","data_type":"Real"},
                    {"name":"R","connection":"Other","node":"ns=2;s=R","data_type":"Real"}],
            "screens":[{"name":"A","objects":[
              {"name":"b","type":"Button","x":0,"y":0,"width":9,"height":9,"on_press":[
                {"do":"set_bit","tag":"R"},{"do":"set_value","tag":"R","value":"abc"},
                {"do":"change_screen","screen":"Z"}]},
              {"name":"l","type":"Lamp","x":0,"y":0,"width":9,"height":9,"tag":"Q"},
              {"name":"n","type":"Line","x":9,"y":9,"width":-9,"height":0}]}]}"#,
        )
        .unwrap_err();
        for want in [
            "must start with opc.tcp",
            "Tag R: the name is used twice",
            "no connection 'Other'",
            "no screen 'Nope'",
            "needs a Bool",
            "'abc' is not a valid Real",
            "no screen 'Z'",
            "no tag 'Q'",
        ] {
            assert!(e.contains(want), "missing {want:?} in:\n{e}");
        }
        assert_eq!(e.lines().count(), 8, "{e}");
    }

    #[test]
    fn renames_follow_everywhere() {
        let mut p = Project::from_json(DEMO).unwrap();
        p.rename_tag("Motor_Start", "M1_Start");
        p.rename_screen("Main", "Motor page");
        p.rename_connection("PLC_1", "Line 1");
        assert_eq!(p.validate(), []);
        let json = p.to_json();
        assert!(!json.contains("\"Motor_Start\"") && !json.contains("\"Main\"") && !json.contains("PLC_1"));
        assert_eq!(p.start_screen, "Motor page");
        assert!(p.tag_used("M1_Start") && !p.tag_used("Motor_Start"));
    }

    #[test]
    fn scripts_and_animations_are_checked_and_renamed() {
        let mut p = Project::from_json(DEMO).unwrap();
        assert_eq!(p.format_version, FORMAT_VERSION);
        p.scripts.push(Script {
            name: "Ramp".into(),
            code: "tags['Speed_Setpoint'] = tags.get(\"Sine\", 0)\nshow_screen('Values')\n".into(),
            on_change: vec!["Mode".into()],
            ..Default::default()
        });
        p.screens[0].on_open = vec![Action::RunScript { script: "Ramp".into() }];
        p.screens[0].objects[0].animations.visibility = Some(Visibility { tag: "Mode".into(), ..Default::default() });
        assert_eq!(p.validate(), []);
        assert_eq!(Project::from_json(&p.to_json()).unwrap(), p);
        for (from, to) in [("Mode", "M"), ("Speed_Setpoint", "SP"), ("Sine", "S")] {
            p.rename_tag(from, to);
            assert!(p.tag_used(to) && !p.tag_used(from));
        }
        p.rename_screen("Values", "V");
        p.rename_script("Ramp", "R");
        assert_eq!(p.validate(), []);
        assert!(p.tag_written("SP") && !p.tag_written("S"));
        p.scripts[0].code += "x = tags['Nope']\n";
        p.scripts[0].every_ms = Some(1);
        p.screens[0].on_open.push(Action::ChangeScreen { screen: "V".into() });
        p.screens[0].objects[0].animations.move_x = Some(Motion { tag: "Clock".into(), to: 0.0, ..Default::default() });
        let e: Vec<String> = p.validate().iter().map(|p| p.to_string()).collect();
        for want in ["can't change to", "'Clock' is a String", "two different values", "100 ms", "Script R: line 3: there is no tag 'Nope'"] {
            assert!(e.iter().any(|e| e.contains(want)), "missing {want:?} in {e:?}");
        }
        assert_eq!(e.len(), 5, "{e:?}");
    }

    #[test]
    fn new_objects_and_alarms_are_checked_and_renamed() {
        let mut p = Project::from_json(DEMO).unwrap();
        let mut trend = Trend::default();
        trend.add_pen("Sine".into());
        trend.add_pen("Speed_Actual".into());
        assert_ne!(trend.pens[0].color, trend.pens[1].color);
        let kinds = [
            Kind::Gauge(Gauge { tag: "Sine".into(), zones: vec![Zone::default()], ..Default::default() }),
            Kind::Slider(Slider { tag: "Mode".into(), ..Default::default() }),
            Kind::Switch(Switch { tag: "Motor_Start".into(), ..Default::default() }),
            Kind::Trend(trend),
            Kind::AlarmList(Default::default()),
            Kind::AlarmIndicator(AlarmIndicator { screen: "Values".into(), ..Default::default() }),
        ];
        let first = p.screens[0].objects.len();
        for kind in kinds {
            let name = format!("new {}", kind.label());
            p.screens[0].objects.push(Object { name, x: 0.0, y: 0.0, width: 99.0, height: 99.0, animations: Default::default(), kind });
        }
        p.alarms.push(Alarm { name: "A".into(), text: "Too fast".into(), tag: "Sine".into(), when: When::Above, limit: 80.0, ..Default::default() });
        assert_eq!(p.validate(), []);
        assert_eq!(Project::from_json(&p.to_json()).unwrap(), p);
        for (from, to) in [("Sine", "S"), ("Mode", "M"), ("Speed_Actual", "SA")] {
            p.rename_tag(from, to);
            assert!(p.tag_used(to) && !p.tag_used(from));
        }
        p.rename_screen("Values", "V");
        assert_eq!(p.validate(), []);
        assert!(p.tag_written("M") && !p.tag_written("SA"));
        let o = &mut p.screens[0].objects;
        let Kind::Slider(s) = &mut o[first + 1].kind else { panic!() };
        s.step = 0.5;
        let Kind::Switch(s) = &mut o[first + 2].kind else { panic!() };
        s.tag = "S".into();
        o[first + 3].kind = Kind::Trend(Trend { seconds: 1, ..Default::default() });
        p.alarms[0].when = When::On;
        p.alarms.push(Alarm { name: "A".into(), tag: "Nope".into(), ..Default::default() });
        let e: Vec<String> = p.validate().iter().map(|p| p.to_string()).collect();
        for want in ["whole numbers", "a switch needs a Bool", "no curves", "10 seconds", "on and off need", "used twice", "no text", "'Nope'"] {
            assert!(e.iter().any(|e| e.contains(want)), "missing {want:?} in {e:?}");
        }
        assert_eq!(e.len(), 8, "{e:?}");
    }

    #[test]
    fn alarm_conditions() {
        let a = Alarm { when: When::Above, limit: 80.0, deadband: 5.0, ..Default::default() };
        assert!(!a.met(80.0, false) && a.met(80.1, false) && a.met(76.0, true) && !a.met(75.0, true));
        let a = Alarm { when: When::Below, limit: 10.0, deadband: 1.0, ..Default::default() };
        assert!(!a.met(10.0, false) && a.met(9.0, false) && a.met(10.5, true) && !a.met(11.0, true));
        assert!(Alarm { when: When::Off, ..Default::default() }.met(0.0, false));
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#1f2933"), Some([0x1f, 0x29, 0x33, 255]));
        assert_eq!(parse_color("#fff8"), Some([255, 255, 255, 0x88]));
        for bad in ["", "red", "#12345", "#ggg", "#é1"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
        assert_eq!(color_text([1, 2, 3, 255]), "#010203");
        assert_eq!(parse_color(&color_text([1, 2, 3, 4])), Some([1, 2, 3, 4]));
    }
}
