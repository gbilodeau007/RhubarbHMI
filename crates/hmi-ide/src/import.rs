//! Importing tags: from a RhubarbPi project's TPO_OPCUA, or from a running server.

use crate::app::App;
use crate::jobs::{Job, finished};
use egui::{ComboBox, RichText, TextEdit};
use hmi_core::{Connection, PlcType, Project, Security, Tag, free_name};
use pi_opcua::client::{ConnectOptions, SecurityMode};
use pi_opcua::opcua::types::{Identifier, NodeClass, NodeId, Variant};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const MAX_TAGS: usize = 5000;
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    pub node: String,
    pub data_type: PlcType,
    pub writable: bool,
    pub comment: String,
}

/// What can be imported, and why other tags can't.
#[derive(Debug, Default, PartialEq)]
pub struct Tags {
    pub found: Vec<Found>,
    pub skipped: Vec<String>,
}

/// How a RhubarbPi program's OPC UA server is reached.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerSettings {
    pub port: u16,
    pub encrypted: bool,
    pub user: String,
}

pub struct Import {
    title: String,
    tags: Tags,
    chosen: HashSet<usize>,
    /// From a RhubarbPi project: its server's settings, and whether to take them.
    server: Option<ServerSettings>,
    take_server: bool,
    connection: String,
    filter: String,
    job: Option<Job<Result<Tags, String>>>,
    pub error: Option<String>,
}

impl Import {
    fn new(title: String, connection: String) -> Import {
        Import {
            title,
            tags: Tags::default(),
            chosen: HashSet::new(),
            server: None,
            take_server: true,
            connection,
            filter: String::new(),
            job: None,
            error: None,
        }
    }

    pub fn from_file(text: &str, file: &str, connection: String) -> Import {
        let mut i = Import::new(format!("Import tags from {file}"), connection);
        match from_piproj(text) {
            Ok((tags, server)) => {
                i.chosen = (0..tags.found.len()).collect();
                (i.tags, i.server) = (tags, Some(server));
            }
            Err(e) => i.error = Some(e),
        }
        i
    }

    pub fn from_server(connection: String) -> Import {
        Import::new("Import tags from an OPC UA server".into(), connection)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn found(&self) -> &[Found] {
        &self.tags.found
    }
}

/// The import window. Returns false once it is closed.
pub fn show(ctx: &egui::Context, app: &mut App) -> bool {
    let Some(mut im) = app.import.take() else { return false };
    if let Some(r) = finished(&mut im.job) {
        match r.and_then(|r| r) {
            Ok(tags) => {
                im.chosen.clear();
                im.tags = tags;
            }
            Err(e) => im.error = Some(e),
        }
    }
    let (mut open, mut done) = (true, false);
    egui::Window::new(im.title.clone()).id(egui::Id::unique("import")).open(&mut open).default_pos([420.0, 120.0]).default_size([620.0, 480.0]).collapsible(false).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label("Connection");
            ComboBox::from_id_salt("import_connection").selected_text(&im.connection).show_ui(ui, |ui| {
                for c in &app.project.connections {
                    ui.selectable_value(&mut im.connection, c.name.clone(), format!("{}  {}", c.name, c.url));
                }
            });
            let connection = app.project.connections.iter().find(|c| c.name == im.connection);
            if im.server.is_none()
                && let Some(c) = connection
            {
                if ui.add_enabled(im.job.is_none(), egui::Button::new("Read tags")).clicked() {
                    im.error = None;
                    let opts = options(c, app.passwords.get(&c.name), app.data.join("pki"));
                    im.job = Some(Job::task(ctx, &app.rt, browse(opts)));
                }
                ui.weak(&c.url);
                if im.busy() {
                    ui.spinner();
                }
            }
        });
        if let Some(s) = &im.server {
            let login = if s.user.is_empty() { "no login".to_string() } else { format!("user {}", s.user) };
            let text = format!("Set the connection's port ({}), security and user ({login}) from this project", s.port);
            ui.checkbox(&mut im.take_server, text);
        }
        if let Some(e) = &im.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        let there = |f: &Found| app.project.tags.iter().any(|t| t.connection == im.connection && t.node == f.node);
        let find = im.filter.to_lowercase();
        let shown: Vec<usize> = (0..im.tags.found.len()).filter(|i| im.tags.found[*i].name.to_lowercase().contains(&find)).collect();
        if !im.tags.found.is_empty() {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut im.filter).hint_text("Find").desired_width(160.0));
                if ui.button("Choose all shown").clicked() {
                    im.chosen.extend(&shown);
                }
                if ui.button("Choose none").clicked() {
                    im.chosen.clear();
                }
            });
        }
        ui.separator();
        let height = ui.spacing().interact_size.y;
        let room = (ui.available_height() - 70.0).max(120.0);
        egui::ScrollArea::vertical().max_height(room).auto_shrink([false, false]).show_rows(ui, height, shown.len(), |ui, rows| {
            for &i in &shown[rows] {
                let f = &im.tags.found[i];
                if there(f) {
                    ui.add_enabled(false, egui::Checkbox::new(&mut true, format!("{}  (in the project)", f.name)));
                    continue;
                }
                let mut on = im.chosen.contains(&i);
                let access = if f.writable { "" } else { ", read only" };
                let r = ui.checkbox(&mut on, format!("{}  ({}{access})", f.name, f.data_type)).on_hover_text(&f.node);
                if r.changed() {
                    if on { im.chosen.insert(i) } else { im.chosen.remove(&i) };
                }
            }
        });
        ui.separator();
        if !im.tags.skipped.is_empty() {
            let text = RichText::new(format!("{} can't be imported", im.tags.skipped.len())).weak();
            ui.label(text).on_hover_text(im.tags.skipped.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
        }
        let count = im.chosen.iter().filter(|i| !there(&im.tags.found[**i])).count();
        ui.horizontal(|ui| {
            let can = count > 0 && app.project.connections.iter().any(|c| c.name == im.connection);
            if ui.add_enabled(can, egui::Button::new(format!("Import {count} tags"))).clicked() {
                done = true;
            }
        });
    });
    if done {
        let mut chosen: Vec<usize> = im.chosen.iter().copied().collect();
        chosen.sort_unstable();
        let chosen: Vec<&Found> = chosen.into_iter().map(|i| &im.tags.found[i]).collect();
        let server = im.server.as_ref().filter(|_| im.take_server);
        let n = add(&mut app.project, &im.connection, &chosen, server);
        app.step = true;
        app.status = format!("Imported {n} tags");
        return false;
    }
    if open {
        app.import = Some(im);
    }
    open
}

/// Adds the tags that the connection doesn't have yet; returns how many.
pub fn add(p: &mut Project, connection: &str, tags: &[&Found], server: Option<&ServerSettings>) -> usize {
    if let (Some(s), Some(c)) = (server, p.connections.iter_mut().find(|c| c.name == connection)) {
        c.url = with_port(&c.url, s.port);
        c.user = s.user.clone();
        c.security = match (s.encrypted, c.security) {
            (true, _) => Security::SignAndEncrypt,
            (false, now) => now,
        };
    }
    let mut n = 0;
    for f in tags {
        if p.tags.iter().any(|t| t.connection == connection && t.node == f.node) {
            continue;
        }
        let name = free_name(&f.name, |x| p.tag_index(x).is_some());
        p.tags.push(Tag { name, connection: connection.into(), node: f.node.clone(), data_type: f.data_type, comment: f.comment.clone() });
        n += 1;
    }
    n
}

fn with_port(url: &str, port: u16) -> String {
    let rest = url.strip_prefix("opc.tcp://").unwrap_or(url);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = match host.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) && (!h.contains(':') || h.ends_with(']')) => h,
        _ => host,
    };
    format!("opc.tcp://{host}:{port}/{path}")
}

// ---- RhubarbPi projects ---------------------------------------------------------

/// The tags of a RhubarbPi project's TPO_OPCUA. The file is read as plain JSON, for
/// the few parts needed, so that other versions of the format mostly work too.
pub fn from_piproj(text: &str) -> Result<(Tags, ServerSettings), String> {
    let p: Value = serde_json::from_str(text).map_err(|e| format!("This is not a RhubarbPi project: {e}"))?;
    let blocks = p["blocks"].as_array().ok_or("This is not a RhubarbPi project.")?;
    let instance = blocks
        .iter()
        .map(|b| &b["kind"]["Db"]["Instance"])
        .find(|i| same(i["fb"].as_str().unwrap_or_default(), "TPO_OPCUA"))
        .ok_or("The project has no TPO_OPCUA. Add one in RhubarbPi Studio and choose the tags it shows.")?;
    let start = |name: &str| {
        let v = items(&instance["start"]).find(|s| same(str(&s["name"]), name))?;
        pi_opcua::plc_types::parse_int(str(&v["value"]))
    };
    let server = ServerSettings {
        port: start("Port").and_then(|p| u16::try_from(p).ok()).filter(|p| *p != 0).unwrap_or(4840),
        encrypted: start("Security") == Some(1),
        user: str(&instance["opcua"]["user"]).trim().into(),
    };
    let mut tags = Tags::default();
    for t in items(&instance["opcua"]["tags"]) {
        let operand = str(&t["operand"]).trim();
        let label = str(&t["label"]).trim();
        let name = if label.is_empty() { operand.replace('"', "") } else { label.to_string() };
        match operand_type(&p, operand) {
            Some((data_type, comment)) => tags.found.push(Found {
                node: format!("ns=2;s=Tags.{name}"),
                name,
                data_type,
                writable: t["writable"].as_bool().unwrap_or(false),
                comment,
            }),
            None => tags.skipped.push(format!("{name}: its type was not found in the project")),
        }
    }
    if tags.found.is_empty() && tags.skipped.is_empty() {
        return Err("The project's TPO_OPCUA shows no tags. Choose them on its page in RhubarbPi Studio.".into());
    }
    Ok((tags, server))
}

fn str(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn named<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    items(list).find(|v| same(str(&v["name"]), name))
}

/// The type and comment of `"Tag"`, `"DB".member.member[1]` or `%MW10`.
fn operand_type(p: &Value, operand: &str) -> Option<(PlcType, String)> {
    if let Some(address) = operand.strip_prefix('%') {
        let size = address.get(1..)?.chars().next()?.to_ascii_uppercase();
        let ty = match size {
            'B' => PlcType::Byte,
            'W' => PlcType::Word,
            'D' => PlcType::DWord,
            'X' | '0'..='9' => PlcType::Bool,
            _ => return None,
        };
        return Some((ty, String::new()));
    }
    let path = split(operand);
    let (first, rest) = path.split_first()?;
    if rest.is_empty()
        && let Some(t) = named(&p["tags"], first)
    {
        return Some((elementary(str(&t["data_type"]))?, str(&t["comment"]).into()));
    }
    let db = named(&p["blocks"], first)?;
    let (mut ty, mut comment) = (String::new(), String::new());
    let mut members = db_members(p, &db["kind"]["Db"]);
    for (i, part) in rest.iter().enumerate() {
        if part.starts_with('[') {
            // Array[1..4] of Int, also Array[1..4, 1..2] of Int
            let of = ty.to_ascii_lowercase().find(" of ")?;
            ty = ty[of + 4..].trim().to_string();
        } else {
            if i > 0 {
                members = type_members(p, &ty);
            }
            let m = members.iter().find(|m| same(str(&m["name"]), part))?;
            (ty, comment) = (str(&m["data_type"]).trim().to_string(), str(&m["comment"]).to_string());
        }
    }
    Some((elementary(&ty)?, comment))
}

/// `"Data".a.b[1]` as `Data`, `a`, `b`, `[1]`.
fn split(operand: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    for c in operand.chars() {
        match c {
            '"' => quoted = !quoted,
            '.' if !quoted => parts.push(String::new()),
            '[' if !quoted => parts.push("[".into()),
            c => parts.last_mut().expect("never empty").push(c),
        }
    }
    parts.retain(|p| !p.is_empty());
    parts
}

fn db_members<'a>(p: &'a Value, db: &'a Value) -> Vec<&'a Value> {
    if let Some(vars) = db["Global"]["vars"].as_array() {
        return vars.iter().collect();
    }
    type_members(p, db["OfType"]["udt"].as_str().or(db["Instance"]["fb"].as_str()).unwrap_or_default())
}

/// The members of a data type or a function block.
fn type_members<'a>(p: &'a Value, name: &str) -> Vec<&'a Value> {
    let name = name.trim().trim_matches('"');
    if let Some(u) = named(&p["udts"], name) {
        return items(&u["members"]).collect();
    }
    let Some(fb) = named(&p["blocks"], name) else { return Vec::new() };
    let interface = &fb["kind"]["Fb"]["code"]["interface"];
    ["input", "output", "in_out", "static"].iter().flat_map(|s| items(&interface[*s])).collect()
}

/// As RhubarbPi's OPC UA server shows the type.
fn elementary(name: &str) -> Option<PlcType> {
    match name.trim().to_ascii_lowercase().as_str() {
        "time" => Some(PlcType::DInt),
        "time_of_day" | "tod" => Some(PlcType::UDInt),
        "date" => Some(PlcType::UInt),
        "char" => Some(PlcType::USInt),
        other => other.parse().ok(),
    }
}

// ---- Running servers ------------------------------------------------------------

fn options(c: &Connection, password: Option<&String>, pki: PathBuf) -> ConnectOptions {
    let mut o = ConnectOptions::new(&c.url);
    o.mode = match c.security {
        Security::None => SecurityMode::None,
        Security::Sign => SecurityMode::Sign,
        Security::SignAndEncrypt => SecurityMode::SignAndEncrypt,
    };
    o.user = (!c.user.is_empty()).then(|| (c.user.clone(), password.cloned().unwrap_or_default()));
    o.pki_dir = pki;
    o.timeout = Duration::from_secs(5);
    o
}

/// Every variable with a type a tag can have, below the Objects folder.
pub async fn browse(opts: ConnectOptions) -> Result<Tags, String> {
    let c = pi_opcua::client::Connection::connect(&opts).await.map_err(|e| format!("{e:#}"))?;
    let r = tokio::time::timeout(Duration::from_secs(60), read(&c)).await;
    c.disconnect().await;
    r.map_err(|_| "The server has too many variables to read within a minute.".to_string())?.map_err(|e| format!("{e:#}"))
}

async fn read(c: &pi_opcua::client::Connection) -> Result<Tags, Box<dyn std::error::Error + Send + Sync>> {
    let mut tags = Tags::default();
    let mut variables: Vec<(NodeId, String)> = Vec::new();
    let mut seen = HashSet::new();
    let mut open = vec![(NodeId::objects_folder_id(), String::new(), 0)];
    while let Some((node, path, depth)) = open.pop() {
        for item in c.browse(&node).await? {
            // The server's own data (namespace 0) says nothing about the machine.
            if item.node_id.namespace == 0 || !seen.insert(item.node_id.clone()) {
                continue;
            }
            let path = if path.is_empty() { item.browse_name.clone() } else { format!("{path}.{}", item.browse_name) };
            match item.node_class {
                NodeClass::Variable if variables.len() < MAX_TAGS => variables.push((item.node_id.clone(), path.clone())),
                NodeClass::Variable => continue,
                NodeClass::Object => {}
                _ => continue,
            }
            if depth < MAX_DEPTH {
                open.push((item.node_id, path, depth + 1));
            }
        }
    }
    if variables.len() == MAX_TAGS {
        tags.skipped.push(format!("Only the first {MAX_TAGS} variables were read"));
    }
    let nodes: Vec<NodeId> = variables.iter().map(|(n, _)| n.clone()).collect();
    for ((node, path), info) in variables.iter().zip(c.variable_info(&nodes).await?) {
        let name = name_of(node, path);
        let single = !matches!(info.value.value, Some(Variant::Array(_)));
        match info.plc_type.or_else(|| info.value.value.as_ref().and_then(PlcType::of_variant)) {
            Some(data_type) if single => {
                tags.found.push(Found { name, node: node.to_string(), data_type, writable: info.writable, comment: String::new() });
            }
            _ => tags.skipped.push(format!("{name}: not a single value of a type a tag can have")),
        }
    }
    tags.found.sort_by_key(|f| f.name.to_lowercase());
    Ok(tags)
}

/// `Tags.Motor` (RhubarbPi) as `Motor`, `"DB1"."Speed"` (Siemens) as `DB1.Speed`.
fn name_of(node: &NodeId, path: &str) -> String {
    match &node.identifier {
        Identifier::String(s) => {
            let s = s.as_ref().replace('"', "");
            s.strip_prefix("Tags.").map(str::to_string).unwrap_or(s)
        }
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLC: &str = r#"{"tags":[{"name":"Motor","data_type":"bool","comment":"M1"},{"name":"T","data_type":"Time"}],
      "udts":[{"name":"Drive","members":[{"name":"Speed","data_type":"Real"},{"name":"Limits","data_type":"Array[1..2] of Int"}]}],
      "blocks":[
        {"name":"Data","kind":{"Db":{"Global":{"vars":[{"name":"D1","data_type":"\"Drive\""},{"name":"List","data_type":"Array[1..4] of \"Drive\""}]}}}},
        {"name":"Pump","kind":{"Fb":{"code":{"interface":{"input":[{"name":"Run","data_type":"Bool"}],"static":[{"name":"Count","data_type":"UDInt"}]}}}}},
        {"name":"Pump_DB","kind":{"Db":{"Instance":{"fb":"Pump"}}}},
        {"name":"Ua","kind":{"Db":{"Instance":{"fb":"TPO_OPCUA","start":[{"name":"Port","value":"4841"},{"name":"Security","value":"1"}],
          "opcua":{"user":"op","password":"secret","tags":[
            {"operand":"\"Motor\"","writable":true},{"operand":"\"T\"","label":"Delay"},{"operand":"\"Data\".D1.Speed"},
            {"operand":"\"Data\".List[2].Limits[1]"},{"operand":"\"Pump_DB\".Count"},{"operand":"%MW10"},{"operand":"%M3.1"},{"operand":"\"Gone\""}]}}}}}]}"#;

    #[test]
    fn rhubarbpi_project() {
        let (tags, server) = from_piproj(PLC).unwrap();
        let found: Vec<_> = tags.found.iter().map(|f| (f.name.as_str(), f.data_type.name())).collect();
        assert_eq!(
            found,
            [("Motor", "Bool"), ("Delay", "DInt"), ("Data.D1.Speed", "Real"), ("Data.List[2].Limits[1]", "Int"), ("Pump_DB.Count", "UDInt"), ("%MW10", "Word"), ("%M3.1", "Bool")]
        );
        assert_eq!(tags.found[0].node, "ns=2;s=Tags.Motor");
        assert_eq!((tags.found[0].writable, tags.found[0].comment.as_str()), (true, "M1"));
        assert_eq!(tags.skipped.len(), 1);
        assert_eq!(server, ServerSettings { port: 4841, encrypted: true, user: "op".into() });

        let mut p = Project::new("x");
        let all: Vec<&Found> = tags.found.iter().collect();
        assert_eq!(add(&mut p, "PLC_1", &all, Some(&server)), 7);
        assert_eq!(add(&mut p, "PLC_1", &all, Some(&server)), 0, "a second import adds nothing");
        assert_eq!(p.connections[0].url, "opc.tcp://127.0.0.1:4841/");
        assert_eq!(p.connections[0].security, Security::SignAndEncrypt);
        assert!(!p.to_json().contains("secret"));
        assert_eq!(p.validate(), []);
    }

    #[test]
    fn not_a_plc_project() {
        for (text, want) in [("x", "not a RhubarbPi"), ("{}", "not a RhubarbPi"), (r#"{"blocks":[]}"#, "no TPO_OPCUA")] {
            let e = from_piproj(text).unwrap_err();
            assert!(e.contains(want), "{e}");
        }
    }

    #[test]
    fn ports() {
        for (url, want) in [
            ("opc.tcp://10.0.0.96:4840/", "opc.tcp://10.0.0.96:1/"),
            ("opc.tcp://plc", "opc.tcp://plc:1/"),
            ("opc.tcp://[::1]:4840/x", "opc.tcp://[::1]:1/x"),
            ("opc.tcp://[::1]", "opc.tcp://[::1]:1/"),
        ] {
            assert_eq!(with_port(url, 1), want);
        }
    }
}
