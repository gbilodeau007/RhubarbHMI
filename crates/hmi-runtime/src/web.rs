//! The web server: the page, the screens, and a WebSocket for each browser.
//!
//! A browser never writes tags. It says which object was used, and the runtime does
//! what the project gives that object, so a browser can do no more than its screens.

use crate::alarms::{self, Alarms};
use crate::access::{Access, is_panel};
use crate::history::History;
use crate::link::{Op, WriteError, Writer};
use crate::scripts::{Event, Scripts};
use crate::operator;
use crate::screen::Show;
use crate::server::Server;
use crate::update;
use crate::store::Store;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::{get, post}};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use hmi_core::{Action, Button, Kind, Project};
use pi_opcua::opcua::types::Variant;
use pi_opcua::plc_types::variant_as_f64;
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Semaphore, broadcast};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;

/// A browser repeats that a button is down; without it the button counts as released.
const HOLD: Duration = Duration::from_secs(2);
/// A browser that answers no ping for this long is gone.
const SILENT: Duration = Duration::from_secs(6);
const SEND: Duration = Duration::from_secs(2);
pub const MAX_BROWSERS: usize = 32;

/// Which browsers get a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Browser(u64),
    /// Those on the panel itself.
    Panel,
    All,
}

/// One project, running.
pub struct App {
    pub project: Project,
    /// What the browser gets of the project.
    pub screens: String,
    /// Changes with each start, so that open pages load the new screens.
    pub run_id: String,
    /// Tells the IDE whether this is its project.
    pub id: String,
    pub store: Arc<Store>,
    /// By tag: the link it is on.
    pub writers: Vec<Writer>,
    pub access: Arc<Access>,
    /// Shown on the page, for a preview.
    pub note: Option<&'static str>,
    pub browsers: Arc<Semaphore>,
    pub scripts: Scripts,
    pub alarms: Alarms,
    pub history: History,
    messages: broadcast::Sender<(To, Value)>,
    next_browser: AtomicU64,
    pub stop: CancellationToken,
}

impl App {
    pub fn new(project: Project, store: Arc<Store>, writers: Vec<Writer>, access: Arc<Access>, note: Option<&'static str>, scripts: Scripts) -> App {
        // The connections, node ids and comments stay here.
        let tags: serde_json::Map<String, Value> =
            project.tags.iter().map(|t| (t.name.clone(), json!(t.data_type))).collect();
        let screens = json!({
            "name": project.name, "panel": project.panel, "start_screen": project.start_screen,
            "tags": tags, "screens": project.screens, "has_alarms": !project.alarms.is_empty(),
        })
        .to_string();
        let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        App {
            id: project.id(),
            alarms: Alarms::new(project.alarms.len()),
            history: History::new(&project),
            project,
            screens,
            run_id: started.as_nanos().to_string(),
            store,
            writers,
            access,
            note,
            browsers: Arc::new(Semaphore::new(MAX_BROWSERS)),
            scripts,
            messages: broadcast::Sender::new(64),
            next_browser: AtomicU64::new(0),
            stop: CancellationToken::new(),
        }
    }

    pub fn push(&self, to: To, message: Value) {
        // An error only means that nobody watches.
        let _ = self.messages.send((to, message));
    }

    /// Runs one action. `keep`: write it later if the link is lost.
    async fn act(&self, a: &Action, keep: bool, event: &Event, browser: u64) -> Result<(), WriteError> {
        if let Action::RunScript { script } = a {
            let i = self.project.scripts.iter().position(|s| s.name == *script);
            let i = i.ok_or_else(|| WriteError::Refused(format!("no script {script}")))?;
            return self.scripts.start(i, event.clone(), Some(browser)).map_err(WriteError::Refused);
        }
        let Some(tag) = a.tag() else { return Ok(()) };
        let refused = || WriteError::Refused(format!("no tag {tag}"));
        let i = self.project.tag_index(tag).ok_or_else(refused)?;
        let op = match a {
            Action::SetBit { .. } => Op::Set(Variant::Boolean(true)),
            Action::ResetBit { .. } => Op::Set(Variant::Boolean(false)),
            Action::InvertBit { .. } => Op::Invert,
            Action::SetValue { value, .. } => {
                Op::Set(self.project.tags[i].data_type.parse_value(value).map_err(WriteError::Refused)?)
            }
            Action::ChangeScreen { .. } | Action::RunScript { .. } | Action::ExitToDesktop => return Ok(()),
        };
        self.writers[i].write(i, op, keep).await
    }

    fn button(&self, screen: &str, object: &str) -> Option<&Button> {
        match &self.project.screen(screen)?.object(object)?.kind {
            Kind::Button(b) => Some(b),
            _ => None,
        }
    }

    /// Checks a typed value and writes it.
    async fn enter(&self, screen: &str, object: &str, text: &str) -> Result<(), String> {
        let kind = self.project.screen(screen).and_then(|s| s.object(object)).map(|o| &o.kind).filter(|k| k.is_input());
        let (tag, min, max) = match kind {
            Some(Kind::IoField(f)) => (&f.tag, f.min, f.max),
            Some(Kind::Slider(s)) => (&s.tag, Some(s.min), Some(s.max)),
            Some(Kind::Switch(s)) => (&s.tag, None, None),
            _ => return Err("This field takes no input.".into()),
        };
        let i = self.project.tag_index(tag).ok_or("The field has no tag.")?;
        let v = self.project.tags[i].data_type.parse_value(text)?;
        if let Some(x) = variant_as_f64(&v) {
            let below = min.is_some_and(|m| x < m);
            let above = max.is_some_and(|m| x > m);
            if !x.is_finite() || below || above {
                return Err(match (min, max) {
                    (Some(a), Some(b)) => format!("The value must be from {a} to {b}."),
                    (Some(a), None) => format!("The value must be {a} or more."),
                    (None, Some(b)) => format!("The value must be {b} or less."),
                    (None, None) => format!("'{text}' is not a valid number."),
                });
            }
        }
        self.writers[i].write(i, Op::Set(v), false).await.map_err(|e| e.to_string())
    }
}

pub fn router(server: Arc<Server>) -> Router {
    Router::new()
        .route("/", get(|| file("text/html; charset=utf-8", include_str!("../web/index.html"))))
        .route("/hmi.js", get(|| file("text/javascript; charset=utf-8", include_str!("../web/hmi.js"))))
        .route("/hmi.css", get(|| file("text/css; charset=utf-8", include_str!("../web/hmi.css"))))
        .route("/screens.json", get(async |State(s): State<Arc<Server>>| {
            file("application/json", s.app().screens.clone()).await
        }))
        .route("/device.json", get(async |State(s): State<Arc<Server>>| {
            file("application/json", s.info().to_string()).await
        }))
        .route("/download", post(download).layer(DefaultBodyLimit::max(32 << 20)))
        .route("/upload", post(upload))
        .route("/update", post(install_update))
        .route("/ws", get(ws))
        .merge(operator::routes())
        .with_state(server)
}

pub(crate) async fn file(kind: &'static str, body: impl IntoResponse) -> Response {
    let mut r = body.into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // frame-ancestors: no other site can put the HMI under its own buttons.
    let csp = "default-src 'self'; img-src 'self' data:; connect-src 'self' ws: wss:; frame-ancestors 'none'";
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(csp));
    r
}

#[derive(Deserialize)]
struct Download {
    #[serde(default)]
    pin: String,
    project: Value,
}

/// Whether a request comes from the panel's own computer.
pub(crate) fn from_panel(peer: SocketAddr, headers: &HeaderMap) -> bool {
    is_panel(peer.ip(), headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default())
}

/// Not from web pages: this header is one that a page of another site can't send.
fn from_studio(headers: &HeaderMap) -> Result<(), Response> {
    if headers.contains_key(header::ORIGIN) || !headers.contains_key("x-rhubarbhmi") {
        return Err((StatusCode::FORBIDDEN, "only for RhubarbHMI Studio").into_response());
    }
    Ok(())
}

fn pin(headers: &HeaderMap) -> &str {
    headers.get("x-rhubarbhmi-pin").and_then(|v| v.to_str().ok()).unwrap_or_default()
}

/// Gives the IDE the stored project: `{"project": …}` or `{"error": text}`.
async fn upload(State(server): State<Arc<Server>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if let Err(r) = from_studio(&headers) {
        return r;
    }
    let result = server.authorize(pin(&headers), from_panel(peer, &headers)).and_then(|()| server.upload());
    let answer = match result {
        Ok(p) => json!({ "project": p }),
        Err(e) => {
            log::warn!("opening the project from {peer} refused: {e}");
            json!({ "error": e })
        }
    };
    file("application/json", answer.to_string()).await
}

/// Takes a new version of the runtime: `{"version": text}` or `{"error": text}`.
async fn install_update(State(server): State<Arc<Server>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Body) -> Response {
    if let Err(r) = from_studio(&headers) {
        return r;
    }
    // All checks before the file is read
    let allowed = server.takes_updates().and_then(|()| server.authorize(pin(&headers), from_panel(peer, &headers)));
    let result = match allowed {
        Err(e) => {
            // Read all the same: Studio looks at the answer only after it sent everything
            let mut rest = body.into_data_stream();
            let mut left = update::MAX_SIZE;
            while let Some(Ok(part)) = rest.next().await
                && left > 0
            {
                left = left.saturating_sub(part.len());
            }
            Err(e)
        }
        Ok(()) => match to_bytes(body, update::MAX_SIZE).await {
            Err(_) => Err("The update did not arrive complete.".into()),
            Ok(program) => tokio::spawn(async move { server.update(program.into()).await })
                .await
                .unwrap_or_else(|_| Err("The runtime failed on this update.".into())),
        },
    };
    let answer = match result {
        Ok(v) => json!({ "version": v }),
        Err(e) => {
            log::warn!("update from {peer} refused: {e}");
            json!({ "error": e })
        }
    };
    file("application/json", answer.to_string()).await
}

/// Takes a project from the IDE and runs it. The answer is `{"error": text or null}`.
async fn download(
    State(server): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Err(r) = from_studio(&headers) {
        return r;
    }
    let panel = from_panel(peer, &headers);
    // In a task: it must not end halfway if the IDE goes away.
    let result = tokio::spawn(async move {
        let d: Download = serde_json::from_str(&body).map_err(|e| format!("The download is damaged: {e}"))?;
        server.authorize(&d.pin, panel)?;
        server.download(&d.project.to_string()).await
    })
    .await
    .unwrap_or_else(|_| Err("The runtime failed on this project.".into()));
    if let Err(e) = &result {
        log::warn!("download from {peer} refused: {e}");
    }
    file("application/json", json!({ "error": result.err() }).to_string()).await
}

async fn ws(
    State(server): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    up: WebSocketUpgrade,
) -> Response {
    let get = |h| headers.get(h).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let host = get(header::HOST);
    // Browsers let any web page open a WebSocket here, but say which page it is.
    let origin = get(header::ORIGIN);
    if origin.split_once("://").map(|(_, o)| o) != Some(host) {
        return (StatusCode::FORBIDDEN, "wrong origin").into_response();
    }
    let app = server.app();
    let Ok(place) = app.browsers.clone().try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many browsers").into_response();
    };
    let panel = is_panel(peer.ip(), host);
    up.max_message_size(8 * 1024).on_upgrade(move |socket| async move {
        log::info!("browser {peer} connected{}", if panel { " (the panel)" } else { "" });
        let (out, mut input) = socket.split();
        let id = app.next_browser.fetch_add(1, Ordering::Relaxed);
        let mut b = Browser { id, app, out, panel, login: None, down: Vec::new(), trends: Vec::new(), heard: Instant::now(), drew: None, server };
        b.serve(&mut input).await;
        b.drawing(false);
        b.release_all().await;
        log::info!("browser {peer} gone");
        drop(place);
    })
}

/// What a browser sends.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Login { pin: String },
    /// The login from before the page lost its connection.
    Resume { token: String },
    Logout,
    Press { screen: String, object: String },
    /// Buttons are still down.
    Hold,
    /// The page draws.
    Alive,
    Release { screen: String, object: String, click: bool },
    Input { screen: String, object: String, value: String },
    /// It shows another screen.
    Open { screen: String },
    /// It wants the trends of this screen, and no others.
    Trends { screen: String },
    /// Alarms were acknowledged: their numbers.
    Acknowledge { ids: Vec<u64> },
}

struct Down {
    screen: String,
    object: String,
    held: Instant,
}

/// The connection is gone.
struct Gone;

struct Browser {
    id: u64,
    app: Arc<App>,
    out: SplitSink<WebSocket, Message>,
    panel: bool,
    login: Option<String>,
    down: Vec<Down>,
    /// The trends it shows, each with the last step it has.
    trends: Vec<(usize, Option<u64>)>,
    heard: Instant,
    /// When the page last said that it draws.
    drew: Option<Instant>,
    /// Counts the panel's pages that draw, and switches its screen.
    server: Arc<Server>,
}

impl Browser {
    async fn serve(&mut self, input: &mut futures_util::stream::SplitStream<WebSocket>) {
        let _ = self.talk(input).await;
    }

    async fn talk(&mut self, input: &mut futures_util::stream::SplitStream<WebSocket>) -> Result<(), Gone> {
        let mut changed = self.app.store.subscribe();
        let mut messages = self.app.messages.subscribe();
        let mut alarms = self.app.alarms.subscribe();
        let mut history = self.app.history.subscribe();
        let stop = self.app.stop.clone();
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let hello = json!({ "type": "hello", "run": self.app.run_id, "panel": self.panel, "note": self.app.note });
        self.send(hello).await?;
        let (mut seen, mut seen_alarms) = (0, 0);
        changed.mark_changed();
        if !self.app.project.alarms.is_empty() {
            alarms.mark_changed();
        }
        loop {
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                m = input.next() => {
                    let Some(Ok(m)) = m else { return Err(Gone) };
                    self.heard = Instant::now();
                    match m {
                        Message::Text(t) => match serde_json::from_str(&t) {
                            Ok(r) => self.handle(r).await?,
                            Err(_) => return Err(Gone),
                        },
                        Message::Close(_) => return Ok(()),
                        _ => {}
                    }
                }
                _ = changed.changed() => {
                    changed.borrow_and_update();
                    let (version, message) = self.app.store.changes(seen);
                    seen = version;
                    self.send(message).await?;
                }
                _ = alarms.changed() => {
                    alarms.borrow_and_update();
                    let (version, message) = self.app.alarms.changes(&self.app.project.alarms, seen_alarms);
                    seen_alarms = version;
                    self.send(message).await?;
                }
                _ = history.changed() => {
                    history.borrow_and_update();
                    self.send_trends().await?;
                }
                Ok((to, message)) = messages.recv() => {
                    if to == To::All || to == To::Browser(self.id) || (to == To::Panel && self.panel) {
                        self.send(message).await?;
                    }
                }
                _ = tick.tick() => {
                    if self.heard.elapsed() > SILENT {
                        return Err(Gone);
                    }
                    self.put(Message::Ping(Default::default())).await?;
                    if self.drew.is_some_and(|t| t.elapsed() > SILENT) {
                        self.drawing(false);
                    }
                    if self.down.iter().any(|d| d.held.elapsed() > HOLD) {
                        self.release_all().await;
                        self.notice("The button was released: the browser stopped answering.").await?;
                    }
                    if self.login.as_ref().is_some_and(|t| !self.app.access.valid(t)) {
                        self.login = None;
                        self.auth(None).await?;
                    }
                }
            }
        }
    }

    /// Counts the page while it draws, if it is the panel's own.
    fn drawing(&mut self, on: bool) {
        if self.panel && on != self.drew.is_some() {
            if on {
                self.server.panels.fetch_add(1, Ordering::Relaxed);
            } else {
                self.server.panels.fetch_sub(1, Ordering::Relaxed);
            }
        }
        self.drew = on.then(Instant::now);
    }

    async fn handle(&mut self, r: Request) -> Result<(), Gone> {
        match r {
            Request::Login { pin } => {
                // Logging in is not needed on the panel.
                let result = if self.panel { Ok(String::new()) } else { self.app.access.login(&pin) };
                match result {
                    Ok(t) => {
                        self.login = Some(t).filter(|t| !t.is_empty());
                        self.auth(None).await
                    }
                    Err(e) => self.auth(Some(e)).await,
                }
            }
            Request::Resume { token } => {
                self.login = Some(token).filter(|t| self.app.access.valid(t));
                self.auth(None).await
            }
            Request::Logout => {
                self.release_all().await;
                if let Some(t) = self.login.take() {
                    self.app.access.logout(&t);
                }
                self.auth(None).await
            }
            Request::Press { screen, object } => self.press(screen, object).await,
            Request::Alive => {
                self.drawing(true);
                Ok(())
            }
            Request::Hold => {
                let now = Instant::now();
                self.down.iter_mut().for_each(|d| d.held = now);
                Ok(())
            }
            Request::Release { screen, object, click } => {
                let Some(i) = self.down.iter().position(|d| d.screen == screen && d.object == object) else {
                    return Ok(());
                };
                let d = self.down.remove(i);
                if let Err(e) = self.release(&d).await {
                    self.notice(&e.to_string()).await?;
                }
                if click && let Some(b) = self.app.clone().button(&screen, &object) {
                    self.run(&b.on_click, &Event::Button { kind: "click", screen, object }).await?;
                }
                Ok(())
            }
            Request::Open { screen } => {
                let app = self.app.clone();
                match app.project.screen(&screen) {
                    // Someone who only watches changes nothing by it.
                    Some(s) if !s.on_open.is_empty() && self.may_operate() => {
                        self.run(&s.on_open, &Event::Open { screen }).await.map(|_| ())
                    }
                    _ => Ok(()),
                }
            }
            Request::Trends { screen } => {
                let all = self.app.history.trends.iter().enumerate();
                self.trends = all.filter(|(_, t)| t.screen == screen).map(|(i, _)| (i, None)).collect();
                self.send_trends().await
            }
            Request::Acknowledge { ids } => {
                if !self.may_operate() {
                    return self.send(json!({ "type": "login_needed" })).await;
                }
                self.app.alarms.acknowledge(&ids, alarms::clock());
                Ok(())
            }
            Request::Input { screen, object, value } => {
                let result = if self.may_operate() {
                    self.app.enter(&screen, &object, &value).await
                } else {
                    Err("Log in to operate.".into())
                };
                let error = result.err();
                self.send(json!({ "type": "input", "object": object, "error": error })).await
            }
        }
    }

    async fn send_trends(&mut self) -> Result<(), Gone> {
        for k in 0..self.trends.len() {
            let (i, since) = self.trends[k];
            let (last, message) = self.app.history.changes(i, since);
            self.trends[k].1 = Some(last);
            if let Some(m) = message {
                self.send(m).await?;
            }
        }
        Ok(())
    }

    fn may_operate(&self) -> bool {
        self.panel || self.login.as_ref().is_some_and(|t| self.app.access.renew(t))
    }

    async fn press(&mut self, screen: String, object: String) -> Result<(), Gone> {
        let app = self.app.clone();
        let Some(b) = app.button(&screen, &object) else { return Ok(()) };
        if self.down.iter().any(|d| d.screen == screen && d.object == object) {
            return Ok(());
        }
        // Changing screens is open to everyone.
        if b.actions().any(Action::operates) && !self.may_operate() {
            return self.send(json!({ "type": "login_needed" })).await;
        }
        // Down before anything is written: if the browser goes away meanwhile, it is
        // released all the same.
        let event = Event::Button { kind: "press", screen: screen.clone(), object: object.clone() };
        self.down.push(Down { screen, object, held: Instant::now() });
        if self.run(&b.on_press, &event).await? {
            if let Some(d) = self.down.last_mut() {
                d.held = Instant::now();
            }
        } else {
            // Nothing reached the PLC, so there is nothing to undo.
            self.down.pop();
        }
        Ok(())
    }

    /// Runs actions in order, up to the first that fails. Whether any may have acted.
    async fn run(&mut self, actions: &[Action], event: &Event) -> Result<bool, Gone> {
        let mut acted = actions.is_empty();
        for a in actions {
            if let Action::ChangeScreen { screen } = a {
                self.send(json!({ "type": "screen", "screen": screen })).await?;
                acted = true;
                continue;
            }
            if *a == Action::ExitToDesktop {
                acted = true;
                if let Err(e) = self.exit() {
                    self.notice(&e).await?;
                    break;
                }
                continue;
            }
            match self.app.act(a, false, event, self.id).await {
                Ok(()) => acted = true,
                Err(e) => {
                    acted |= matches!(e, WriteError::Unknown(_));
                    self.notice(&e.to_string()).await?;
                    break;
                }
            }
        }
        Ok(acted)
    }

    /// Runs what a button does on release: every action, even if one fails.
    async fn release(&mut self, d: &Down) -> Result<(), WriteError> {
        let app = self.app.clone();
        let event = Event::Button { kind: "release", screen: d.screen.clone(), object: d.object.clone() };
        let mut result = Ok(());
        for a in app.button(&d.screen, &d.object).into_iter().flat_map(|b| &b.on_release) {
            if let Action::ChangeScreen { screen } = a {
                let _ = self.send(json!({ "type": "screen", "screen": screen })).await;
            } else if *a == Action::ExitToDesktop {
                if let Err(e) = self.exit() {
                    let _ = self.notice(&e).await;
                }
            } else if let Err(e) = app.act(a, true, &event, self.id).await {
                log::warn!("release of {} on {}: {e}", d.object, d.screen);
                result = Err(e);
            }
        }
        result
    }

    /// Leaves the HMI for the desktop, on the panel's own screen only.
    fn exit(&self) -> Result<(), String> {
        if self.app.note.is_some() {
            return Err("On the panel, this goes to the desktop.".into());
        }
        if !self.panel {
            return Err("This works only on the panel itself.".into());
        }
        self.server.display.show(Show::Desktop)
    }

    async fn release_all(&mut self) {
        for d in std::mem::take(&mut self.down) {
            let _ = self.release(&d).await;
        }
    }

    async fn auth(&mut self, error: Option<String>) -> Result<(), Gone> {
        let operator = self.panel || self.login.is_some();
        let m = json!({ "type": "auth", "operator": operator, "token": self.login, "error": error });
        self.send(m).await
    }

    async fn notice(&mut self, text: &str) -> Result<(), Gone> {
        self.send(json!({ "type": "notice", "text": text })).await
    }

    async fn send(&mut self, v: Value) -> Result<(), Gone> {
        self.put(Message::Text(v.to_string().into())).await
    }

    async fn put(&mut self, m: Message) -> Result<(), Gone> {
        match timeout(SEND, self.out.send(m)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(Gone),
        }
    }
}
