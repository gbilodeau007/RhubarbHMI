//! The real program as a service: updates, the stored project, and the operator window.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_rhubarbhmi-runtime");
const DEMO: &str = include_str!("../../../examples/Scripts_and_animations.hmiproj");

struct Runtime {
    child: Child,
    port: u16,
    data: PathBuf,
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(30))).build().into()
}

fn spawn(data: &Path, port: u16, more: &[&str]) -> Child {
    let mut c = Command::new(PROGRAM);
    c.args(["--bind", "127.0.0.1", "--port", &port.to_string(), "--data"]).arg(data).args(more);
    c.stdin(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

fn start(name: &str, prepare: impl Fn(&Path), more: &[&str]) -> Runtime {
    let data = std::env::temp_dir().join(format!("hmi-service-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    prepare(&data);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let child = spawn(&data, port, more);
    Runtime { child, port, data }
}

impl Runtime {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn info(&self) -> Option<Value> {
        let text = agent().get(self.url("/device.json")).call().ok()?.body_mut().read_to_string().ok()?;
        serde_json::from_str(&text).ok()
    }

    fn wait(&self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            if let Some(i) = self.info().filter(&f) {
                return i;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn post(&self, path: &str, body: &[u8]) -> Value {
        let r = agent().post(self.url(path)).header("X-RhubarbHMI", "1").send(body);
        let text = r.unwrap().body_mut().read_to_string().unwrap();
        serde_json::from_str(&text).unwrap_or(text.into())
    }
}

#[test]
fn an_update_takes_over_and_keeps_the_project() {
    let mut r = start("update", |_| (), &[]);
    let first = r.wait("the start", |i| i["updates"] == true);
    let project: Value = serde_json::from_str(DEMO).unwrap();
    assert_eq!(r.post("/upload", b"")["error"], "There is no project on the panel yet.");
    assert_eq!(r.post("/download", json!({ "project": project }).to_string().as_bytes())["error"], Value::Null);
    let stored = r.post("/upload", b"");
    assert_eq!(stored["project"]["name"], project["name"]);
    assert_eq!(stored["project"]["scripts"][0]["code"], project["scripts"][0]["code"]);

    assert!(r.post("/update", b"not a program")["error"].as_str().unwrap().contains("not a RhubarbHMI runtime"));
    let sent = r.post("/update", &std::fs::read(PROGRAM).unwrap());
    assert_eq!(sent["version"], env!("CARGO_PKG_VERSION"));
    let now = r.wait("the update", |i| i["started"] != first["started"]);
    assert_eq!(now["project"], project["name"]);
    // The same process goes on, as the service that systemd knows
    assert!(r.child.try_wait().unwrap().is_none());
    let runs = std::fs::read_link(format!("/proc/{}/exe", r.child.id()));
    if let Ok(runs) = runs {
        assert_eq!(runs, r.data.join("runtime/rhubarbhmi-runtime").canonicalize().unwrap());
    }
    // And one more, from the update itself
    assert!(r.post("/update", &std::fs::read(PROGRAM).unwrap())["error"].is_null());
    r.wait("the second update", |i| i["started"] != now["started"]);
}

#[test]
fn a_broken_update_is_given_up() {
    let prepare = |data: &Path| {
        use std::os::unix::fs::PermissionsExt;
        let f = data.join("runtime/rhubarbhmi-runtime");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let mut r = start("broken", prepare, &[]);
    let mut starts = 1;
    while r.info().is_none() {
        if r.child.try_wait().unwrap().is_some() {
            // As systemd does
            starts += 1;
            assert!(starts < 10, "it never goes back to the installed one");
            r.child = spawn(&r.data, r.port, &[]);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(starts, 5);
    assert!(r.data.join("runtime/failed").exists());
}

#[test]
fn without_scripts_there_are_no_updates() {
    let r = start("no-scripts", |_| (), &["--no-scripts"]);
    assert_eq!(r.wait("the start", |_| true)["updates"], false);
    assert!(r.post("/update", &std::fs::read(PROGRAM).unwrap())["error"].as_str().unwrap().contains("takes no updates"));
}

#[test]
fn the_operator_window_is_for_the_panel_only() {
    let r = start("operator", |_| (), &[]);
    r.wait("the start", |_| true);
    let get = |host: &str, path: &str| {
        let mut a = agent().get(r.url(path)).header("Host", host).call().unwrap();
        (a.status().as_u16(), a.body_mut().read_to_string().unwrap())
    };
    let here = format!("localhost:{}", r.port);
    let (code, page) = get(&here, "/panel");
    assert!(code == 200 && page.contains("RHUBARB HMI"));
    let status: Value = serde_json::from_str(&get(&here, "/panel.json").1).unwrap();
    assert_eq!((&status["kiosk"], &status["version"]), (&json!(false), &json!(env!("CARGO_PKG_VERSION"))));
    assert!(!status["messages"].as_array().unwrap().is_empty());
    for path in ["/panel", "/panel.json"] {
        assert_eq!(get("panel.example", path).0, 403);
    }
    // The other pages stay open to everyone
    assert_eq!(get("panel.example", "/device.json").0, 200);
    assert_eq!(r.post("/panel/start", b"")["error"], "There is no kiosk on this computer.");
    let mut without = agent().post(r.url("/panel/start")).send_empty().unwrap();
    assert_eq!((without.status().as_u16(), without.body_mut().read_to_string().unwrap().contains("only")), (403, true));
}
