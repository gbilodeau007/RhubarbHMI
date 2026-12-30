//! Drives the whole window without a display: real clicks, drags and keys.
//! `SHOTS=folder cargo test -p hmi-ide` also saves pictures.

use egui::{Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use hmi_core::{Action, Kind, PlcType, Project, Tag};
use hmi_ide::app::{App, Page, Tab};
use hmi_ide::device;
use hmi_runtime::{Server, Settings, Values};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/Simulator_demo.hmiproj");

type Ui = Harness<'static, App>;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hmi-ide-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn window(name: &str) -> Ui {
    let app = App::new(&egui::Context::default(), folder(name));
    let mut h = Harness::builder()
        .with_size(vec2(1500.0, 920.0))
        .with_max_steps(50)
        .with_accessibility_check(false)
        .with_context_setup(hmi_ide::app::set_up)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    h.run_steps(3);
    h
}

fn shot(h: &mut Ui, name: &str) {
    if let Some(d) = std::env::var_os("SHOTS") {
        std::fs::create_dir_all(&d).unwrap();
        h.render().unwrap().save(PathBuf::from(d).join(format!("{name}.png"))).unwrap();
    }
}

/// Presses, moves in small steps and lets go, as a hand does.
fn drag(h: &mut Ui, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for i in 1..=8 {
        h.hover_at(from + (to - from) * i as f32 / 8.0);
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(3);
}

fn click(h: &mut Ui, at: Pos2, modifiers: Modifiers) {
    h.hover_at(at);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event_modifiers(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }, modifiers);
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn press(h: &mut Ui, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// Panel pixels to window position.
fn at(h: &Ui, x: f64, y: f64) -> Pos2 {
    h.state().canvas.window_pos(x, y)
}

fn until(h: &mut Ui, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(h) {
        assert!(start.elapsed() < Duration::from_secs(15), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(30));
        h.run_steps(1);
    }
    h.run_steps(2);
}

#[test]
fn drop_move_size_undo() {
    let mut h = window("edit");
    let (from, to) = (h.get_by_label("Button").rect().center(), at(&h, 400.0, 300.0));
    drag(&mut h, from, to);
    let o = h.state().project.screens[0].objects[0].clone();
    assert_eq!((o.name.as_str(), o.x, o.y, o.width, o.height), ("Button_1", 320.0, 260.0, 160.0, 80.0));
    assert_eq!(h.state().selection, ["Button_1"]);

    let (from, to) = (at(&h, 400.0, 300.0), at(&h, 503.0, 348.0));
    drag(&mut h, from, to);
    let o = h.state().project.screens[0].objects[0].clone();
    assert_eq!((o.x, o.y), (420.0, 310.0), "moved, on the grid");

    let (from, to) = (at(&h, 580.0, 390.0), at(&h, 640.0, 430.0));
    drag(&mut h, from, to);
    let o = h.state().project.screens[0].objects[0].clone();
    assert_eq!((o.x, o.y, o.width, o.height), (420.0, 310.0, 220.0, 120.0), "sized by its corner");
    shot(&mut h, "edit");

    // Each drag is one step.
    let undo = |h: &mut Ui| {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
    };
    undo(&mut h);
    assert_eq!(h.state().project.screens[0].objects[0].width, 160.0);
    undo(&mut h);
    assert_eq!(h.state().project.screens[0].objects[0].x, 320.0);
    undo(&mut h);
    assert!(h.state().project.screens[0].objects.is_empty());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    h.run_steps(3);
    assert_eq!(h.state().project.screens[0].objects.len(), 1);
    assert!(h.state().dirty());
}

#[test]
fn select_arrange_and_keys() {
    let mut h = window("select");
    h.state_mut().open_file(DEMO.as_ref());
    h.run_steps(3);
    shot(&mut h, "demo");
    // Start, then Stop with Shift
    let (a, b) = (at(&h, 130.0, 435.0), at(&h, 317.0, 435.0));
    click(&mut h, a, Modifiers::NONE);
    assert_eq!(h.state().selection, ["Start"]);
    shot(&mut h, "properties");
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    let x = |h: &Ui, n: &str| h.state().project.screens[0].object(n).unwrap().x;
    assert_eq!(x(&h, "Start"), 60.0);
    click(&mut h, b, Modifiers::SHIFT);
    assert_eq!(h.state().selection, ["Start", "Stop"]);
    shot(&mut h, "several");
    press(&mut h, "Left");
    assert_eq!(x(&h, "Stop"), 60.0);
    h.key_press(Key::Delete);
    h.run_steps(3);
    assert!(h.state().project.screens[0].object("Start").is_none());
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    assert_eq!(h.state().selection.len(), h.state().project.screens[0].objects.len());
}

#[test]
fn names_events_and_problems() {
    let mut h = window("props");
    h.state_mut().open_file(DEMO.as_ref());
    h.run_steps(3);
    let jog = at(&h, 500.0, 435.0);
    click(&mut h, jog, Modifiers::NONE);
    press(&mut h, "Events");
    shot(&mut h, "events");
    assert_eq!(h.state().tab, Tab::Events);
    // A tag that goes missing is reported, and the report leads there.
    h.state_mut().project.tags.retain(|t| t.name != "Jog");
    h.run_steps(3);
    assert_eq!(h.state().problems.len(), 3);
    shot(&mut h, "problems");
    let text = h.state().problems[2].to_string();
    press(&mut h, &text);
    assert_eq!(h.state().selection, ["Jog_lamp"]);
    // Renaming by typing: the start screen and the buttons follow.
    press(&mut h, "Values");
    assert_eq!(h.state().page, Page::Screen("Values".into()));
    let field = h.get_all_by_role(egui::accesskit::Role::TextInput).find(|n| n.value().as_deref() == Some("Values")).unwrap();
    field.focus();
    h.run_steps(2);
    let field = h.get_all_by_role(egui::accesskit::Role::TextInput).find(|n| n.value().as_deref() == Some("Values")).unwrap();
    field.type_text("2");
    h.run_steps(3);
    assert_eq!(h.state().project.screens[1].name, "Values2");
    let p = &h.state().project;
    let Kind::Button(b) = &p.screens[0].object("Nav_Values").unwrap().kind else { panic!() };
    assert_eq!(b.on_click, [Action::ChangeScreen { screen: "Values2".into() }]);
    assert_eq!(h.state().page, Page::Screen("Values2".into()));
}

#[test]
fn tags_drop_on_screens_and_objects() {
    let mut h = window("tags");
    let tag = |name: &str, data_type| Tag { name: name.into(), connection: "PLC_1".into(), node: format!("ns=2;s=Tags.{name}"), data_type, comment: String::new() };
    h.state_mut().project.tags = vec![tag("Run", PlcType::Bool), tag("Level", PlcType::Real), tag("Speed", PlcType::Real)];
    h.run_steps(3);
    let (run, level, speed, to) =
        (h.get_by_label("Run").rect().center(), h.get_by_label("Level").rect().center(), h.get_by_label("Speed").rect().center(), at(&h, 200.0, 200.0));
    drag(&mut h, run, to);
    let to = at(&h, 700.0, 400.0);
    drag(&mut h, level, to);
    let kinds = |h: &Ui| h.state().project.screens[0].objects.iter().map(|o| (o.kind.label(), o.kind.tag().unwrap().clone())).collect::<Vec<_>>();
    assert_eq!(kinds(&h), [("Lamp", "Run".into()), ("IO_field", "Level".into())]);
    // Onto the field: it shows the other tag from now on.
    drag(&mut h, speed, to);
    assert_eq!(kinds(&h)[1], ("IO_field", "Speed".to_string()));
    assert_eq!(h.state().problems, []);
}

#[test]
fn import_pages_and_files() {
    let mut h = window("import");
    let dir = folder("import-file");
    let plc = dir.join("plant.piproj");
    let ua = r#"{"operand":"\"Motor\"","writable":true},{"operand":"\"Level\""},{"operand":"\"Gone\""}"#;
    let text = format!(
        r#"{{"tags":[{{"name":"Motor","data_type":"Bool"}},{{"name":"Level","data_type":"Real"}}],"udts":[],
        "blocks":[{{"name":"UA","kind":{{"Db":{{"Instance":{{"fb":"TPO_OPCUA","opcua":{{"user":"operator","tags":[{ua}]}}}}}}}}}}]}}"#
    );
    std::fs::write(&plc, text).unwrap();
    press(&mut h, "HMI tags");
    h.state_mut().import_piproj(&plc);
    h.run_steps(3);
    shot(&mut h, "import");
    press(&mut h, "Import 2 tags");
    assert!(h.state().import.is_none());
    assert_eq!(h.state().project.tags.len(), 2);
    assert_eq!(h.state().project.connections[0].user, "operator");
    shot(&mut h, "tags");
    press(&mut h, "Connections");
    shot(&mut h, "connections");
    press(&mut h, "Settings");
    shot(&mut h, "settings");
    // Saved, changed, and opened again
    let file = dir.join("a.hmiproj");
    assert!(h.state_mut().save_to(&file) && !h.state().dirty());
    h.run_steps(2);
    h.state_mut().project.name = "Changed".into();
    h.run_steps(2);
    assert!(h.state().dirty());
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(3);
    shot(&mut h, "unsaved");
    press(&mut h, "Discard them");
    assert!(h.state().project.tags.is_empty());
    h.state_mut().open_file(&file);
    assert_eq!(h.state().project.tags.len(), 2);
}

#[test]
fn preview_with_made_up_values() {
    let mut h = window("preview");
    h.state_mut().open_file(DEMO.as_ref());
    h.run_steps(3);
    h.key_press(Key::F5);
    h.run_steps(3);
    let url = h.state().preview.as_ref().unwrap().url.clone();
    let get = |url: &str| ureq::get(url).call().unwrap().body_mut().read_to_string().unwrap();
    assert!(get(&url).contains("hmi.js"));
    assert!(get(&format!("{url}screens.json")).contains("Simulator demo"));
    // The preview follows, and takes no downloads.
    h.state_mut().project.name = "Changed".into();
    h.run_steps(2);
    press(&mut h, "Update preview");
    until(&mut h, "the update", |_| get(&format!("{url}screens.json")).contains("Changed"));
    assert!(get(&format!("{url}device.json")).contains("\"downloads\":false"));
    // With the real PLC only after a yes.
    press(&mut h, "Preview with PLC");
    assert!(h.state().preview.as_ref().unwrap().values == Values::Simulated);
    shot(&mut h, "live");
    press(&mut h, "Cancel");
    press(&mut h, "Stop preview");
    assert!(h.state().preview.is_none());
    h.state_mut().close();
}

#[test]
fn download_to_a_panel() {
    let mut h = window("download");
    h.state_mut().open_file(DEMO.as_ref());
    // Without the PLC: nothing listens there.
    h.state_mut().project.connections[0].url = "opc.tcp://127.0.0.1:9/".into();
    let data = folder("panel");
    let port = {
        let app = h.state();
        let _in = app.rt.enter();
        let settings = Settings { data: data.clone(), pin: None, passwords: Default::default(), downloads: true, preview: false, python: None };
        let server = Server::start(settings, Project::new("Old one"), Values::Simulated).unwrap();
        let l = app.rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = l.local_addr().unwrap().port();
        app.rt.spawn(server.serve(l, Default::default()));
        port
    };
    h.state_mut().settings.panel = format!("127.0.0.1:{port}");
    press(&mut h, "Download to panel…");
    press(&mut h, "Download");
    until(&mut h, "the question", |h| h.query_by_label("Replace it").is_some());
    shot(&mut h, "download");
    assert!(!data.join("project.hmiproj").exists(), "nothing is sent before the yes");
    press(&mut h, "Replace it");
    until(&mut h, "the panel's answer", |h| h.query_by_label("same as this project").is_some());
    shot(&mut h, "downloaded");
    assert_eq!(Project::load(&data.join("project.hmiproj")).unwrap(), h.state().project);
}

/// Every object as it comes from the toolbox, and a button whose functions are not filled in.
fn unfinished() -> Project {
    let mut h = window("unfinished-make");
    let i = h.state().screen().unwrap();
    let kinds: Vec<Kind> = vec![
        Kind::Lamp(Default::default()),
        Kind::IoField(Default::default()),
        Kind::Bar(hmi_core::Bar { min: 5.0, max: 5.0, ..Default::default() }),
        Kind::Gauge(hmi_core::Gauge { min: 5.0, max: 5.0, color: "blue".into(), ..Default::default() }),
        Kind::Slider(Default::default()),
        Kind::Switch(Default::default()),
        Kind::Trend(hmi_core::Trend { min: 1.0, max: 1.0, ..Default::default() }),
        Kind::AlarmIndicator(Default::default()),
        Kind::Button(hmi_core::Button {
            on_press: vec![Action::SetBit { tag: String::new() }, Action::SetValue { tag: String::new(), value: String::new() }],
            on_click: vec![Action::ChangeScreen { screen: String::new() }, Action::RunScript { script: String::new() }, Action::ExitToDesktop],
            ..Default::default()
        }),
    ];
    for (n, kind) in kinds.into_iter().enumerate() {
        let o = hmi_core::Object { name: format!("New_{n}"), x: 130.0 * n as f64, y: 50.0, width: 120.0, height: 120.0, animations: Default::default(), kind };
        h.state_mut().project.screens[i].objects.push(o);
    }
    h.state().project.clone()
}

#[test]
fn an_unfinished_project_opens_with_its_problems() {
    let file = folder("unfinished").join("unfinished.hmiproj");
    let project = unfinished();
    project.save(&file).unwrap();
    assert!(Project::load(&file).is_err(), "a panel takes only finished ones");
    let mut h = window("unfinished-open");
    h.state_mut().open_file(&file);
    h.run_steps(5);
    assert!(h.query_by_label("That did not work").is_none());
    assert_eq!(h.state().project, project);
    assert_eq!(h.state().path.as_deref(), Some(&*file));
    assert!(!h.state().dirty());
    assert!(h.state().problems.len() >= 12, "{:?}", h.state().problems);
    shot(&mut h, "unfinished");
    // It can be fixed, saved and opened again
    let text = h.state().problems.iter().find(|p| p.to_string().contains("New_0")).unwrap().to_string();
    press(&mut h, &text);
    assert_eq!(h.state().selection, ["New_0"]);
    h.key_press(Key::Delete);
    h.run_steps(3);
    assert!(h.state().dirty() && h.state_mut().save_to(&file));
    h.state_mut().open_file(&file);
    h.run_steps(3);
    assert_eq!(h.state().project.screens[0].objects.len(), 8);

    // Nor do worse files stop it
    let mut p = project;
    p.panel.width = 0;
    p.panel.height = 0;
    p.start_screen = "Gone".into();
    p.save(&file).unwrap();
    h.state_mut().open_file(&file);
    h.run_steps(5);
    p.screens.clear();
    p.save(&file).unwrap();
    h.state_mut().open_file(&file);
    h.run_steps(5);
    assert_eq!(h.state().page, Page::Settings);
    std::fs::write(&file, "no project").unwrap();
    h.state_mut().open_file(&file);
    h.run_steps(3);
    assert!(h.query_by_label("That did not work").is_some());
}

#[test]
fn open_the_project_that_is_on_a_panel() {
    let mut h = window("from-panel");
    let data = folder("from-panel-data");
    // Its runtime can't use this one, but Studio can fix it.
    let project = unfinished();
    project.save(&data.join("project.hmiproj")).unwrap();
    let port = {
        let app = h.state();
        let _in = app.rt.enter();
        let settings = Settings { data, pin: Some("2580".into()), passwords: Default::default(), downloads: true, preview: false, python: None };
        let server = Server::start(settings, Project::new("Old one"), Values::Simulated).unwrap();
        let l = app.rt.block_on(tokio::net::TcpListener::bind("0.0.0.0:0")).unwrap();
        let port = l.local_addr().unwrap().port();
        app.rt.spawn(server.serve(l, Default::default()));
        port
    };
    // Not localhost, which would need no PIN
    h.state_mut().settings.panel = format!("127.0.0.2:{port}");
    h.state_mut().project.comment = "changed".into();
    press(&mut h, "Panel");
    shot(&mut h, "panel-menu");
    press(&mut h, "Open project from panel…");
    h.state_mut().device.pin = "1111".into();
    press(&mut h, "Open project");
    until(&mut h, "the refusal", |h| h.query_by_label("Wrong PIN.").is_some());
    h.state_mut().device.pin = "2580".into();
    press(&mut h, "Open project");
    until(&mut h, "the question about the changes", |h| h.query_by_label("Discard them").is_some());
    shot(&mut h, "from-panel");
    press(&mut h, "Discard them");
    assert_eq!(h.state().project, project);
    assert!(h.state().path.is_none() && !h.state().device.open);

    // This server takes no updates, and says so before anything is replaced.
    press(&mut h, "Panel");
    press(&mut h, "Update runtime…");
    h.state_mut().device.file = Some("/bin/true".into());
    h.run_steps(2);
    press(&mut h, "Update runtime");
    until(&mut h, "the question", |h| h.query_by_label("Update it").is_some());
    shot(&mut h, "update");
    press(&mut h, "Update it");
    until(&mut h, "the answer", |h| h.query_by_label_contains("takes no updates").is_some());
}

#[test]
#[ignore = "needs cargo build -p hmi-runtime"]
fn update_a_real_runtime() {
    let program = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/rhubarbhmi-runtime"));
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut c = std::process::Command::new(&program);
    let mut child = c.args(["--bind", "127.0.0.1", "--port", &port.to_string(), "--data"]).arg(folder("update-data")).spawn().unwrap();
    let mut h = window("update");
    let base = format!("http://127.0.0.1:{port}");
    until(&mut h, "the runtime", |_| device::read_info(&base).is_ok());
    h.state_mut().settings.panel = format!("127.0.0.1:{port}");
    press(&mut h, "Panel");
    press(&mut h, "Update runtime…");
    h.state_mut().device.file = Some(program);
    h.run_steps(2);
    press(&mut h, "Update runtime");
    until(&mut h, "the question", |h| h.query_by_label("Update it").is_some());
    press(&mut h, "Update it");
    until(&mut h, "the new version", |h| h.query_by_label_contains("Updated. The panel runs version").is_some());
    shot(&mut h, "updated");
    child.kill().unwrap();
    child.wait().unwrap();
}

/// The macOS workflow does the same with a real keyboard, and the runtime as the panel.
#[test]
fn download_by_keyboard_with_the_pin() {
    let mut h = window("download-keys");
    let ctx = h.ctx.clone();
    h.state_mut().request_open(&ctx, DEMO.into());
    h.run_steps(3);
    let data = folder("panel-keys");
    let port = {
        let app = h.state();
        let _in = app.rt.enter();
        let settings = Settings { data: data.clone(), pin: Some("2580".into()), passwords: Default::default(), downloads: true, preview: false, python: None };
        let server = Server::start(settings, Project::new("Old one"), Values::Simulated).unwrap();
        let l = app.rt.block_on(tokio::net::TcpListener::bind("0.0.0.0:0")).unwrap();
        let port = l.local_addr().unwrap().port();
        app.rt.spawn(server.serve(l, Default::default()));
        port
    };
    let key = |h: &mut Ui, n: usize, k: Key, m: Modifiers| {
        for _ in 0..n {
            h.key_press_modifiers(m, k);
            h.run_steps(2);
        }
    };
    let text = |h: &mut Ui, t: &str| {
        h.event(egui::Event::Text(t.into()));
        h.run_steps(2);
    };
    // Project, Edit, Save, Preview, Preview with PLC, Download to panel…
    key(&mut h, 6, Key::Tab, Modifiers::NONE);
    key(&mut h, 1, Key::Space, Modifiers::NONE);
    assert!(h.state().device.open);
    // From no focus back to the last buttons: Download, Check, PIN, address
    key(&mut h, 1, Key::Escape, Modifiers::NONE);
    key(&mut h, 4, Key::Tab, Modifiers::SHIFT);
    // Not localhost, which would need no PIN
    text(&mut h, &format!("127.0.0.2:{port}"));
    assert_eq!(h.state().settings.panel, format!("127.0.0.2:{port}"));
    key(&mut h, 1, Key::Tab, Modifiers::NONE);
    text(&mut h, "2580");
    key(&mut h, 2, Key::Tab, Modifiers::NONE);
    key(&mut h, 1, Key::Space, Modifiers::NONE);
    until(&mut h, "the question", |h| h.query_by_label("Replace it").is_some());
    key(&mut h, 1, Key::Tab, Modifiers::NONE);
    assert!(!data.join("project.hmiproj").exists());
    key(&mut h, 1, Key::Space, Modifiers::NONE);
    until(&mut h, "the panel's answer", |h| h.query_by_label("same as this project").is_some());
    assert_eq!(Project::load(&data.join("project.hmiproj")).unwrap(), h.state().project);
}

#[test]
#[ignore = "needs the pi_opcua simulator on port 4840"]
fn import_from_a_running_server() {
    let mut h = window("live-import");
    press(&mut h, "HMI tags");
    press(&mut h, "Import from OPC UA server…");
    press(&mut h, "Read tags");
    until(&mut h, "the tags", |h| h.state().import.as_ref().is_some_and(|i| !i.busy()));
    let i = h.state().import.as_ref().unwrap();
    assert_eq!(i.error, None);
    let n = i.found().len();
    assert!(i.found().iter().any(|f| f.name == "Commands.Motor_Start" && f.writable && f.node == "ns=2;s=Commands.Motor_Start"));
    press(&mut h, "Choose all shown");
    shot(&mut h, "live-import");
    press(&mut h, &format!("Import {n} tags"));
    assert_eq!(h.state().project.tags.len(), n);
    assert_eq!(h.state().problems, []);
}

#[test]
#[ignore = "needs PIPROJ=a RhubarbPi project"]
fn import_a_real_project() {
    let mut h = window("real-import");
    h.state_mut().import_piproj(std::env::var_os("PIPROJ").unwrap().as_ref());
    h.run_steps(3);
    shot(&mut h, "real-import");
    let i = h.state().import.as_ref().unwrap();
    println!("error {:?}\n{:#?}", i.error, i.found());
}

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/Scripts_and_animations.hmiproj");

#[test]
fn write_a_script_and_run_it_in_the_preview() {
    let mut h = window("scripts");
    h.state_mut().project.tags.push(Tag {
        name: "Level".into(),
        connection: "PLC_1".into(),
        node: "ns=2;s=Tags.Level".into(),
        data_type: PlcType::Real,
        comment: String::new(),
    });
    press(&mut h, "Scripts");
    press(&mut h, "Add script");
    let code = h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    code.focus();
    h.run_steps(2);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput).type_text("if x");
    h.run_steps(2);
    until(&mut h, "the syntax error", |h| !h.state().problems.is_empty());
    let text = h.state().problems[0].to_string();
    assert!(text.starts_with("Script Script_1: line ") && text.contains("SyntaxError"), "{text}");
    shot(&mut h, "script-error");
    // The error leads back there from another page.
    press(&mut h, "Settings");
    press(&mut h, &text);
    assert_eq!(h.state().page, Page::Scripts);
    let s = &mut h.state_mut().project.scripts[0];
    s.code = "tags['Level'] = 5\nprint('level is', tags['Level'])\nprint(event.kind)".into();
    s.on_start = true;
    until(&mut h, "no problems", |h| h.state().problems.is_empty());
    // Written here, so it runs without a question.
    h.key_press(Key::F5);
    h.run_steps(3);
    until(&mut h, "the output", |h| h.query_by_label("Script_1: start").is_some());
    assert!(h.query_by_label("Script_1: level is 5.0").is_some());
    shot(&mut h, "script-output");
    h.state_mut().close();
}

#[test]
fn scripts_of_a_file_run_after_a_yes() {
    let mut h = window("trust");
    h.state_mut().open_file(SCRIPTS.as_ref());
    h.run_steps(3);
    assert_eq!(h.state().problems, []);
    let carriage = at(&h, 120.0, 260.0);
    click(&mut h, carriage, Modifiers::NONE);
    press(&mut h, "Animations");
    shot(&mut h, "animations");
    press(&mut h, "Visibility");
    assert!(h.state().project.screens[0].object("Carriage").unwrap().animations.visibility.is_some());
    assert_eq!(h.state().problems.len(), 1, "it has no tag yet");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    let field = at(&h, 280.0, 115.0);
    click(&mut h, field, Modifiers::NONE);
    shot(&mut h, "appearance");
    h.key_press(Key::F5);
    h.run_steps(3);
    assert!(h.state().preview.is_none());
    shot(&mut h, "trust");
    press(&mut h, "Run them");
    assert!(h.state().preview.is_some());
    press(&mut h, "Scripts");
    shot(&mut h, "script-page");
    h.state_mut().close();
}

const TREND: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/Trend_and_alarms.hmiproj");

#[test]
fn new_objects_and_alarms() {
    let mut h = window("objects");
    h.state_mut().open_file(TREND.as_ref());
    h.run_steps(3);
    assert_eq!(h.state().problems, []);
    // A tag dropped on the trend is one more curve, once.
    let to = at(&h, 850.0, 400.0);
    for _ in 0..2 {
        let from = h.get_by_label("Sine").rect().center();
        drag(&mut h, from, to);
    }
    let Kind::Trend(t) = &h.state().project.screens[0].object("Curves").unwrap().kind else { panic!() };
    assert_eq!(t.pens.len(), 3);
    assert_ne!(t.pens[2].color, t.pens[1].color);
    shot(&mut h, "trend");
    for (name, x, y) in [("gauge", 170.0, 110.0), ("switch", 50.0, 440.0), ("slider", 220.0, 580.0), ("indicator", 1100.0, 40.0)] {
        let p = at(&h, x, y);
        click(&mut h, p, Modifiers::NONE);
        shot(&mut h, name);
    }
    h.state_mut().open(Page::Screen("Alarms".into()));
    h.run_steps(3);
    shot(&mut h, "alarm-list");
    h.state_mut().open(Page::Alarms);
    h.run_steps(3);
    press(&mut h, "Add alarm");
    assert_eq!(h.state().project.alarms.len(), 4);
    shot(&mut h, "alarms");
    let text = h.state().problems[0].to_string();
    assert!(text.starts_with("Alarm Alarm_1: "), "{text}");
    h.state_mut().open(Page::Settings);
    h.run_steps(2);
    press(&mut h, &text);
    assert_eq!(h.state().page, Page::Alarms);
}

#[test]
fn every_new_object_can_be_dropped() {
    let mut h = window("drops");
    for (i, name) in ["Gauge", "Slider", "Switch", "Trend", "Alarm list", "Alarm indicator"].into_iter().enumerate() {
        h.state_mut().selection.clear();
        h.run_steps(2);
        let (from, to) = (h.get_by_label(name).rect().center(), at(&h, 640.0, 360.0));
        drag(&mut h, from, to);
        assert_eq!(h.state().project.screens[0].objects.len(), i + 1, "{name}");
        assert_eq!(h.state().project.screens[0].objects[i].kind.label().replace('_', " "), name);
    }
}

/// As a double-click in Finder does while Studio runs.
#[test]
fn a_file_opened_from_outside_asks_about_unsaved_changes() {
    let mut h = window("outside");
    let ctx = h.ctx.clone();
    h.state_mut().request_open(&ctx, DEMO.into());
    h.run_steps(3);
    assert_eq!(h.state().project.name, "Simulator demo");

    h.state_mut().project.name = "Changed".into();
    h.state_mut().request_open(&ctx, DEMO.into());
    h.run_steps(3);
    assert_eq!(h.state().project.name, "Changed");
    h.get_by_label("Save your changes?");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(h.state().project.name, "Changed");
}

/// The macOS workflow does the same with a real keyboard.
#[test]
fn scripts_are_allowed_by_keyboard() {
    let mut h = window("keyboard");
    let ctx = h.ctx.clone();
    h.state_mut().request_open(&ctx, DEMO.replace("Simulator_demo", "Scripts_and_animations").into());
    h.run_steps(3);
    h.key_press(Key::F5);
    h.run_steps(3);
    h.get_by_label("Run this project's scripts?");
    assert!(h.state().preview.is_none());
    h.key_press(Key::Tab);
    h.run_steps(3);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(h.state().preview.is_some());
    h.state_mut().close();
}

/// All in one frame, as after a slow one.
fn at_once(h: &mut Ui, keys: &[(Modifiers, Key)]) {
    for &(modifiers, key) in keys {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
    }
    h.run_steps(keys.len() + 2);
}

#[test]
fn keys_that_arrive_together_keep_their_order() {
    let mut h = window("together");
    h.state_mut().open_file(DEMO.as_ref());
    h.run_steps(3);
    let count = |h: &Ui| h.state().project.screens[0].objects.len();
    let all = count(&h);
    at_once(&mut h, &[(Modifiers::COMMAND, Key::A), (Modifiers::NONE, Key::Delete)]);
    assert_eq!(count(&h), 0);
    at_once(&mut h, &[(Modifiers::COMMAND, Key::Z)]);
    assert_eq!(count(&h), all);
    // An edit and its undo, too: each is a step of its own
    at_once(&mut h, &[(Modifiers::COMMAND, Key::A), (Modifiers::NONE, Key::Delete), (Modifiers::COMMAND, Key::Z)]);
    assert_eq!(count(&h), all);
}

#[test]
fn keys_for_a_dialog_wait_until_it_is_there() {
    let mut h = window("dialog");
    let ctx = h.ctx.clone();
    h.state_mut().request_open(&ctx, DEMO.replace("Simulator_demo", "Scripts_and_animations").into());
    h.run_steps(3);
    at_once(&mut h, &[(Modifiers::NONE, Key::F5), (Modifiers::NONE, Key::Tab), (Modifiers::NONE, Key::Space)]);
    assert!(h.state().preview.is_some());
    h.state_mut().close();
}

/// A slow computer draws rarely: typing must not need a pass for each character.
#[test]
fn an_address_and_a_pin_typed_at_once() {
    let mut h = window("typed");
    h.state_mut().open_file(DEMO.as_ref());
    h.run_steps(3);
    let tab = (Modifiers::NONE, Key::Tab);
    at_once(&mut h, &[tab, tab, tab, tab, tab, tab, (Modifiers::NONE, Key::Space), (Modifiers::NONE, Key::Escape)]);
    assert!(h.state().device.open);
    let back = (Modifiers::SHIFT, Key::Tab);
    at_once(&mut h, &[back, back, back, back]);
    let press = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let type_in = |h: &mut Ui, t: &str| {
        for c in t.chars() {
            let events = &mut h.input_mut().events;
            events.extend([press(Key::from_name(&c.to_string()).unwrap()), egui::Event::Text(c.into())]);
        }
    };
    type_in(&mut h, "10.1.0.18:8090");
    h.input_mut().events.push(press(Key::Tab));
    type_in(&mut h, "2580");
    // The address, Tab, the PIN
    h.run_steps(3);
    assert_eq!(h.state().settings.panel, "10.1.0.18:8090");
    assert_eq!(h.state().device.pin, "2580");
}
