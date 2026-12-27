//! Python scripts. They run one after the other in one Python process beside the
//! runtime, so a script can neither crash nor stop the screens. A script that takes too
//! long is ended together with that process.

use crate::link::{Op, WriteError};
use crate::web::{App, To};
use hmi_core::{PlcType, Script};
use pi_opcua::opcua::types::Variant;
use pi_opcua::plc_types::variant_as_f64;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, timeout, timeout_at};
use tokio_util::sync::CancellationToken;

const WORKER: &str = include_str!("worker.py");
/// How long a script may run.
pub const LIMIT: Duration = Duration::from_secs(5);
/// Python on a slow panel that is still starting up.
const LOAD: Duration = Duration::from_secs(60);
const MAX_WAITING: usize = 64;
const MAX_OUTPUT: usize = 300;

/// The usual name of the Python program.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// Why a script runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Event {
    /// `press`, `release` or `click`
    Button { kind: &'static str, screen: String, object: String },
    Open { screen: String },
    Change { tag: usize },
    Timer,
    Start,
}

struct Job {
    script: usize,
    event: Event,
    /// The browser it comes from.
    browser: Option<u64>,
}

pub struct Scripts {
    tx: mpsc::Sender<Job>,
    /// What waits by itself: it is not added twice.
    waiting: Mutex<HashSet<(usize, Event)>>,
    /// Why scripts don't run at all.
    problem: Mutex<Option<String>>,
    output: Mutex<VecDeque<String>>,
    /// No new events; ends once all that wait have run.
    closing: CancellationToken,
    ended: CancellationToken,
}

pub struct Queue(mpsc::Receiver<Job>);

impl Scripts {
    pub fn new() -> (Scripts, Queue) {
        let (tx, rx) = mpsc::channel(MAX_WAITING);
        let scripts = Scripts {
            tx,
            waiting: Mutex::default(),
            problem: Mutex::default(),
            output: Mutex::default(),
            closing: CancellationToken::new(),
            ended: CancellationToken::new(),
        };
        (scripts, Queue(rx))
    }

    /// Runs a script soon, without waiting for it.
    pub fn start(&self, script: usize, event: Event, browser: Option<u64>) -> Result<(), String> {
        if let Some(p) = &*self.problem.lock().unwrap() {
            return Err(p.clone());
        }
        let own = browser.is_none().then(|| (script, event.clone()));
        if own.clone().is_some_and(|w| !self.waiting.lock().unwrap().insert(w)) {
            return Ok(());
        }
        self.tx.try_send(Job { script, event, browser }).map_err(|_| {
            own.map(|w| self.waiting.lock().unwrap().remove(&w));
            "too many scripts are waiting".to_string()
        })
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap().clone()
    }

    /// What scripts printed, and their errors: the last lines.
    pub fn output(&self) -> Vec<String> {
        self.output.lock().unwrap().iter().cloned().collect()
    }

    fn add_output(&self, line: String) {
        let mut o = self.output.lock().unwrap();
        if o.len() == MAX_OUTPUT {
            o.pop_front();
        }
        o.push_back(line);
    }

    /// Lets the scripts that wait still run, such as those of released buttons.
    pub async fn finish(&self) {
        self.closing.cancel();
        let _ = timeout(LIMIT + Duration::from_secs(1), self.ended.cancelled()).await;
    }
}

/// Runs the project's scripts until [`Scripts::finish`]. `python`: `None` if scripts are
/// switched off. `folder`: where scripts find and leave files.
pub fn run(app: Arc<App>, queue: Queue, python: Option<PathBuf>, folder: PathBuf) {
    if app.project.scripts.is_empty() {
        app.scripts.ended.cancel();
        return;
    }
    let Some(python) = python else {
        let p = "Scripts are switched off on this panel (--no-scripts).";
        log::warn!("{p}");
        *app.scripts.problem.lock().unwrap() = Some(p.into());
        app.scripts.ended.cancel();
        return;
    };
    tokio::spawn(triggers(app.clone()));
    tokio::spawn(async move {
        let mut w = Worker { app: app.clone(), python, folder, process: None, last: HashMap::new() };
        w.work(queue.0).await;
        app.scripts.ended.cancel();
    });
}

/// Starts scripts by themselves: at the start, by time, and when tags change.
async fn triggers(app: Arc<App>) {
    let closing = app.scripts.closing.clone();
    let mut changed = app.store.subscribe();
    // With the PLC's values, if it is there.
    let ready = async { while !app.store.all_connected() && changed.changed().await.is_ok() {} };
    tokio::select! {
        _ = closing.cancelled() => return,
        _ = timeout(Duration::from_secs(5), ready) => {}
    }
    let start = |i: usize, event| {
        if let Err(e) = app.scripts.start(i, event, None)
            && app.scripts.problem().is_none()
        {
            log::warn!("script {}: {e}", app.project.scripts[i].name);
        }
    };
    let mut watched: BTreeMap<usize, (Vec<usize>, Option<Value>)> = BTreeMap::new();
    for (i, s) in app.project.scripts.iter().enumerate() {
        if s.on_start {
            start(i, Event::Start);
        }
        if let Some(ms) = s.every_ms {
            let (app, closing) = (app.clone(), closing.clone());
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(ms.max(100) as u64));
                tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
                loop {
                    tokio::select! {
                        _ = closing.cancelled() => return,
                        _ = tick.tick() => drop(app.scripts.start(i, Event::Timer, None)),
                    }
                }
            });
        }
        for t in s.on_change.iter().filter_map(|t| app.project.tag_index(t)) {
            watched.entry(t).or_insert_with(|| (Vec::new(), app.store.get(t))).0.push(i);
        }
    }
    while !watched.is_empty() {
        tokio::select! {
            _ = closing.cancelled() => return,
            r = changed.changed() => if r.is_err() { return },
        }
        for (t, (scripts, last)) in &mut watched {
            // Without a value it has not changed: the PLC may come back with the same one.
            let Some(now) = app.store.get(*t) else { continue };
            if last.as_ref() == Some(&now) {
                continue;
            }
            // The first value is no change either.
            if last.replace(now).is_some() {
                scripts.iter().for_each(|i| start(*i, Event::Change { tag: *t }));
            }
        }
    }
}

struct Process {
    child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Process {
    async fn say(&mut self, v: Value) -> bool {
        self.input.write_all(format!("{v}\n").as_bytes()).await.is_ok()
    }

    /// Its next message; `None` when it ended.
    async fn next(&mut self) -> Option<Value> {
        let line = self.output.next_line().await.ok()??;
        Some(serde_json::from_str(&line).unwrap_or_default())
    }
}

struct Worker {
    app: Arc<App>,
    python: PathBuf,
    folder: PathBuf,
    process: Option<Process>,
    /// The last error of scripts that run by themselves, to report each once.
    last: HashMap<usize, String>,
}

impl Worker {
    async fn work(&mut self, mut rx: mpsc::Receiver<Job>) {
        let app = self.app.clone();
        let closing = app.scripts.closing.clone();
        // At once, so that the first press doesn't wait for Python.
        if let Err(e) = self.start().await {
            log::error!("{e}");
            app.scripts.add_output(e.clone());
            *app.scripts.problem.lock().unwrap() = Some(e);
            return;
        }
        loop {
            let idle = async {
                match &mut self.process {
                    Some(p) => p.next().await,
                    None => std::future::pending().await,
                }
            };
            let job = tokio::select! {
                biased;
                j = rx.recv() => j,
                _ = closing.cancelled() => return,
                // From a thread that a script left running
                m = idle => {
                    match m {
                        Some(m) => self.handle(None, m).await,
                        None => self.process = None,
                    }
                    continue;
                }
            };
            let Some(job) = job else { return };
            if job.browser.is_none() {
                app.scripts.waiting.lock().unwrap().remove(&(job.script, job.event.clone()));
            }
            let result = self.perform(&job).await;
            self.report(&job, result);
            if self.process.is_none() {
                let _ = self.start().await;
            }
        }
    }

    async fn start(&mut self) -> Result<(), String> {
        self.process = None;
        let _ = std::fs::create_dir_all(&self.folder);
        let mut c = Command::new(&self.python);
        c.args(["-u", "-c", WORKER]).current_dir(&self.folder).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true);
        // Not stopped by Ctrl+C before the runtime: it still has buttons to release.
        #[cfg(unix)]
        c.process_group(0);
        #[cfg(windows)]
        c.creation_flags(NO_WINDOW);
        let mut child = c.spawn().map_err(|e| format!("Scripts don't run: cannot start Python ({}): {e}", self.python.display()))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("no pipes to Python".into());
        };
        let mut p = Process { child, input, output: BufReader::new(output).lines() };
        p.say(load(&self.app.project.scripts)).await;
        let m = timeout(LOAD, p.next()).await.ok().flatten().ok_or("Scripts don't run: Python ended or did not answer")?;
        if self.last.is_empty() && self.app.scripts.output().is_empty() {
            log::info!("scripts run with Python {}", m["version"].as_str().unwrap_or("?"));
            for (name, failure) in m["failed"].as_object().into_iter().flatten() {
                let line = format!("{name}{}", failure_text(failure));
                log::warn!("script {line}");
                self.app.scripts.add_output(line);
            }
        }
        self.process = Some(p);
        Ok(())
    }

    async fn perform(&mut self, job: &Job) -> Result<(), String> {
        if self.process.is_none() {
            self.start().await.map_err(|e| format!(": {e}"))?;
        }
        let project = &self.app.project;
        let mut event = json!({ "kind": "start", "screen": null, "object": null, "tag": null, "value": null });
        match &job.event {
            Event::Button { kind, screen, object } => {
                (event["kind"], event["screen"], event["object"]) = (json!(kind), json!(screen), json!(object));
            }
            Event::Open { screen } => (event["kind"], event["screen"]) = (json!("open"), json!(screen)),
            Event::Change { tag } => {
                (event["kind"], event["tag"]) = (json!("change"), json!(project.tags[*tag].name));
                event["value"] = self.app.store.get(*tag).unwrap_or_default();
            }
            Event::Timer => event["kind"] = json!("timer"),
            Event::Start => {}
        }
        let run = json!({ "run": project.scripts[job.script].name, "event": event });
        let deadline = Instant::now() + LIMIT;
        if let Some(p) = &mut self.process {
            p.say(run).await;
        }
        loop {
            let Some(p) = &mut self.process else { return Err(": Python ended".into()) };
            match timeout_at(deadline, p.next()).await {
                Ok(Some(m)) if m["t"] == "done" => {
                    return if m["failure"].is_null() { Ok(()) } else { Err(failure_text(&m["failure"])) };
                }
                Ok(Some(m)) => self.handle(Some(job), m).await,
                Ok(None) => self.process = None,
                Err(_) => {
                    let _ = p.child.kill().await;
                    self.process = None;
                    return Err(format!(" ran longer than {} s and was stopped; `shared` is empty again", LIMIT.as_secs()));
                }
            }
        }
    }

    /// Does what a script asks for.
    async fn handle(&mut self, job: Option<&Job>, m: Value) {
        let app = self.app.clone();
        let text = |k: &str| m[k].as_str().unwrap_or_default();
        let to = |other: To| job.and_then(|j| j.browser).map_or(other, To::Browser);
        let tag = || app.project.tag_index(text("tag")).ok_or_else(|| format!("there is no tag '{}'", text("tag")));
        let answer = match text("t") {
            "read" => tag().map(|i| json!({ "value": app.store.get(i), "type": app.project.tags[i].data_type })),
            "write" => match tag() {
                Ok(i) => {
                    // As the functions of a button: what a release writes is kept if the
                    // link is lost.
                    let keep = job.is_some_and(|j| matches!(j.event, Event::Button { kind: "release", .. }));
                    self.write(i, &m["value"], keep).await.map(|()| json!({}))
                }
                Err(e) => Err(e),
            },
            "screen" if app.project.screen(text("screen")).is_none() => Err(format!("there is no screen '{}'", text("screen"))),
            "screen" => {
                app.push(to(To::Panel), json!({ "type": "screen", "screen": text("screen") }));
                Ok(json!({}))
            }
            "message" => return app.push(to(To::All), json!({ "type": "notice", "text": text("text") })),
            "print" => {
                let name = job.map_or("(thread)", |j| &app.project.scripts[j.script].name);
                log::info!("script {name}: {}", text("text"));
                return app.scripts.add_output(format!("{name}: {}", text("text")));
            }
            _ => return,
        };
        if let Some(p) = &mut self.process {
            p.say(answer.unwrap_or_else(|e| json!({ "error": e }))).await;
        }
    }

    async fn write(&self, tag: usize, value: &Value, keep: bool) -> Result<(), String> {
        let t = &self.app.project.tags[tag];
        let v = to_variant(t.data_type, value).map_err(|e| format!("'{}': {e}", t.name))?;
        match self.app.writers[tag].write(tag, Op::Set(v), keep).await {
            Ok(()) | Err(WriteError::Kept(_)) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn report(&mut self, job: &Job, result: Result<(), String>) {
        let Err(e) = result else {
            self.last.remove(&job.script);
            return;
        };
        if job.browser.is_none() && self.last.insert(job.script, e.clone()).as_ref() == Some(&e) {
            return;
        }
        let line = format!("{}{e}", self.app.project.scripts[job.script].name);
        log::warn!("script {line}");
        let notice = json!({ "type": "notice", "text": format!("Script {line}") });
        self.app.scripts.add_output(line);
        match job.browser {
            Some(b) => self.app.push(To::Browser(b), notice),
            // An operator can do nothing about it, whoever makes the project can.
            None if self.app.note.is_some() => self.app.push(To::All, notice),
            None => {}
        }
    }
}

#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

fn load(scripts: &[Script]) -> Value {
    let map: serde_json::Map<String, Value> = scripts.iter().map(|s| (s.name.clone(), json!(s.code))).collect();
    json!({ "scripts": map })
}

/// `[line or null, text]` as text after the script's name.
fn failure_text(f: &Value) -> String {
    let text = f[1].as_str().unwrap_or("failed");
    if f[0].is_null() { format!(": {text}") } else { format!(", line {}: {text}", f[0]) }
}

/// A script's value as the PLC's type.
fn to_variant(ty: PlcType, v: &Value) -> Result<Variant, String> {
    let text = match (ty, v) {
        (PlcType::String, Value::String(s)) => s.clone(),
        (PlcType::String, _) => return Err("it is a String, use str()".into()),
        (_, Value::Bool(b)) => u8::from(*b).to_string(),
        (_, Value::Number(n)) => match n.as_f64() {
            Some(x) if n.is_f64() && !matches!(ty, PlcType::Real | PlcType::LReal) => {
                if x.fract() != 0.0 {
                    return Err(format!("its type is {ty}, and {x} is not a whole number: use round() or int()"));
                }
                format!("{x:.0}")
            }
            _ => n.to_string(),
        },
        _ => return Err(format!("its type is {ty}, it can't be set to {v}")),
    };
    let v = ty.parse_value(&text)?;
    if variant_as_f64(&v).is_some_and(|x| !x.is_finite()) { Err(format!("{text} is out of range for {ty}")) } else { Ok(v) }
}

/// Finds syntax errors without running anything: line and text by script. `Err` if
/// Python can't be started. Blocks for as long as Python takes.
pub fn check(python: &Path, scripts: &[Script]) -> Result<BTreeMap<String, (usize, String)>, String> {
    use std::io::{BufRead, Write};
    let mut c = std::process::Command::new(python);
    // -I: nothing from the current folder is run.
    c.args(["-I", "-u", "-c", WORKER]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, NO_WINDOW);
    let mut child = c.spawn().map_err(|e| format!("cannot start {}: {e}", python.display()))?;
    let mut talk = || -> std::io::Result<String> {
        // Dropped at the end, which ends Python too.
        let mut input = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        writeln!(input, "{}", load(scripts))?;
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?).read_line(&mut line)?;
        Ok(line)
    };
    let answer = talk();
    let _ = child.wait();
    let m: Value = serde_json::from_str(&answer.map_err(|e| e.to_string())?).map_err(|_| "Python did not answer".to_string())?;
    let failed = m["failed"].as_object().into_iter().flatten();
    Ok(failed.map(|(n, f)| (n.clone(), (f[0].as_u64().unwrap_or(1) as usize, f[1].as_str().unwrap_or_default().into()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_fit_the_plc_type() {
        assert_eq!(to_variant(PlcType::Int, &json!(3.0)), Ok(Variant::Int16(3)));
        assert_eq!(to_variant(PlcType::Real, &json!(3)), Ok(Variant::Float(3.0)));
        assert_eq!(to_variant(PlcType::Bool, &json!(true)), Ok(Variant::Boolean(true)));
        assert_eq!(to_variant(PlcType::LWord, &json!(u64::MAX)), Ok(Variant::UInt64(u64::MAX)));
        assert_eq!(to_variant(PlcType::String, &json!("5")), Ok(Variant::String("5".into())));
        for (ty, v) in [
            (PlcType::Int, json!(3.5)),
            (PlcType::Int, json!(40000)),
            (PlcType::Int, json!("3")),
            (PlcType::Bool, json!(2)),
            (PlcType::Real, json!(1e40)),
            (PlcType::String, json!(5)),
        ] {
            assert!(to_variant(ty, &v).is_err(), "{ty} {v}");
        }
    }

    #[test]
    fn syntax_errors_have_a_line() {
        let s = |name: &str, code: &str| Script { name: name.into(), code: code.into(), ..Default::default() };
        let e = check(Path::new(PYTHON), &[s("good", "print('x')"), s("bad", "x = 1\nif x\n  y = 2")]).unwrap();
        assert_eq!(e.keys().collect::<Vec<_>>(), ["bad"]);
        assert_eq!(e["bad"].0, 2);
        assert!(check(Path::new("no-such-python"), &[]).is_err());
    }
}
