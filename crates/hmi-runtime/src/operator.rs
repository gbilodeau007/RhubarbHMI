//! The operator window: a page for the desktop of the panel's own computer that shows how
//! the runtime is, and starts the HMI on the screen again. It is laid out as the RhubarbPi panel.

use crate::messages;
use crate::screen::Show;
use crate::server::Server;
use crate::web::{file, from_panel};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::{get, post}};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

pub fn routes() -> Router<Arc<Server>> {
    Router::new()
        .route("/panel", get(|| file("text/html; charset=utf-8", include_str!("../web/panel.html"))))
        .route("/panel.js", get(|| file("text/javascript; charset=utf-8", include_str!("../web/panel.js"))))
        .route("/panel.css", get(|| file("text/css; charset=utf-8", include_str!("../web/panel.css"))))
        .route("/panel.json", get(status))
        .route("/panel/start", post(start))
        .layer(middleware::from_fn(only_here))
}

async fn only_here(ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, r: Request, next: Next) -> Response {
    if from_panel(peer, &headers) {
        next.run(r).await
    } else {
        (StatusCode::FORBIDDEN, "only on the panel itself").into_response()
    }
}

/// The address other computers reach this one at.
fn address() -> Option<String> {
    // Connecting a UDP socket sends nothing; it only picks the way out.
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|a| !a.is_unspecified() && !a.is_loopback()).map(|a| a.to_string())
}

async fn status(State(s): State<Arc<Server>>, headers: HeaderMap) -> Response {
    let read = |p| std::fs::read_to_string(p).ok().map(|s| s.trim_matches(['\0', '\n', ' ']).to_string()).filter(|s: &String| !s.is_empty());
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let port = host.rsplit_once(':').map_or("80", |(_, p)| p);
    let mut v = s.info();
    v["name"] = json!(read("/proc/sys/kernel/hostname"));
    v["type"] = json!(read("/proc/device-tree/model").unwrap_or_else(|| format!("{} computer ({})", std::env::consts::OS, std::env::consts::ARCH)));
    v["address"] = json!(address().map(|a| format!("{a}:{port}")));
    v["kiosk"] = json!(s.display.has_kiosk());
    v["shown"] = json!(s.display.hmi_shown());
    v["messages"] = messages::last(|m| json!({ "t": m.time, "level": m.level.as_str(), "text": m.text })).into();
    file("application/json", v.to_string()).await
}

/// Shows the HMI on the whole screen: `{"error": text or null}`.
async fn start(State(s): State<Arc<Server>>, headers: HeaderMap) -> Response {
    // One that a page of another site can't send
    if !headers.contains_key("x-rhubarbhmi") {
        return (StatusCode::FORBIDDEN, "only for the operator window").into_response();
    }
    let error: Value = s.display.show(Show::Hmi).err().into();
    file("application/json", json!({ "error": error }).to_string()).await
}
