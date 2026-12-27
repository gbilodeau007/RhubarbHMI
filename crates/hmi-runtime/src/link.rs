//! The link to one OPC UA server: reads its tags all the time, writes on request, and
//! connects again when it is lost.

use crate::store::{Store, to_json};
use hmi_core::{Connection as Config, PlcType, Security, Tag};
use pi_opcua::client::{ConnectOptions, Connection, SecurityMode, parse_node_id};
use pi_opcua::opcua::types::{DataValue, NodeId, StatusCode, Variant};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior, timeout};
use tokio_util::sync::CancellationToken;

const RETRY: Duration = Duration::from_secs(2);
/// How long a server may take to answer before the link counts as lost.
const ANSWER: Duration = Duration::from_secs(3);
/// A command not sent by then is dropped, so that a press never acts long after it.
const FRESH: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone)]
pub enum Op {
    Set(Variant),
    Invert,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WriteError {
    /// It was not written.
    Refused(String),
    /// It may have been written.
    Unknown(String),
    /// It will be written once the link is back.
    Kept(String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Refused(e) | WriteError::Unknown(e) | WriteError::Kept(e) => f.write_str(e),
        }
    }
}

pub(crate) struct Request {
    pub tag: usize,
    pub op: Op,
    /// Written once the link is back, if it is lost: for what a button does on release.
    keep: bool,
    deadline: Instant,
    pub reply: oneshot::Sender<Result<(), WriteError>>,
}

/// Sends writes to a link.
#[derive(Clone)]
pub struct Writer(pub(crate) mpsc::Sender<Request>);

impl Writer {
    pub async fn write(&self, tag: usize, op: Op, keep: bool) -> Result<(), WriteError> {
        let (reply, answer) = oneshot::channel();
        let r = Request { tag, op, keep, deadline: Instant::now() + FRESH, reply };
        if self.0.send(r).await.is_err() {
            return Err(WriteError::Refused("the runtime is stopping".into()));
        }
        // The link always answers; it is only dropped when the runtime stops.
        answer.await.unwrap_or_else(|_| Err(WriteError::Unknown("the runtime is stopping".into())))
    }
}

/// A release write that could not be sent.
pub struct Kept {
    node: NodeId,
    name: String,
    op: Op,
}

struct Point {
    /// Index in the project's tags.
    index: usize,
    node: NodeId,
    name: String,
    data_type: PlcType,
}

pub struct Link {
    index: usize,
    name: String,
    opts: ConnectOptions,
    update: Duration,
    points: Vec<Point>,
    store: Arc<Store>,
    rx: mpsc::Receiver<Request>,
    /// Release writes to send once the link is back.
    kept: Vec<Kept>,
    stop: CancellationToken,
}

impl Link {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        index: usize,
        config: &Config,
        password: Option<String>,
        tags: &[Tag],
        pki: PathBuf,
        store: Arc<Store>,
        stop: CancellationToken,
        kept: Vec<Kept>,
    ) -> anyhow::Result<(Link, Writer)> {
        let mut opts = ConnectOptions::new(&config.url);
        opts.mode = match config.security {
            Security::None => SecurityMode::None,
            Security::Sign => SecurityMode::Sign,
            Security::SignAndEncrypt => SecurityMode::SignAndEncrypt,
        };
        if !config.user.is_empty() {
            opts.user = Some((config.user.clone(), password.unwrap_or_default()));
        }
        opts.pki_dir = pki;
        opts.timeout = ANSWER;
        let points = tags
            .iter()
            .enumerate()
            .filter(|(_, t)| t.connection == config.name)
            .map(|(index, t)| {
                Ok(Point { index, node: parse_node_id(&t.node, 2)?, name: t.name.clone(), data_type: t.data_type })
            })
            .collect::<anyhow::Result<_>>()?;
        let (tx, rx) = mpsc::channel(64);
        let link = Link {
            index,
            name: config.name.clone(),
            opts,
            update: Duration::from_millis(config.update_ms as u64),
            points,
            store,
            rx,
            kept,
            stop,
        };
        Ok((link, Writer(tx)))
    }

    /// Runs until it is stopped; returns the release writes it still holds.
    pub async fn run(mut self) -> Vec<Kept> {
        let mut last_error = String::new();
        while !self.stop.is_cancelled() {
            let opts = self.opts.clone();
            // A task, because a connection dropped halfway would stay open.
            let mut connecting = tokio::spawn(async move { Connection::connect(&opts).await });
            let Some(connected) = self.offline(&mut connecting).await else {
                tokio::spawn(async move {
                    if let Ok(Ok(c)) = connecting.await {
                        c.disconnect().await;
                    }
                });
                break;
            };
            match connected.unwrap_or_else(|e| Err(e.into())) {
                Ok(c) => {
                    log::info!("{}: connected to {}", self.name, self.opts.url);
                    let e = self.online(&c).await;
                    if !self.stop.is_cancelled() {
                        log::warn!("{}: link lost: {e}", self.name);
                    }
                    last_error.clear();
                    self.store.set_connected(self.index, false);
                    self.store.set_values(self.points.iter().map(|p| (p.index, None)));
                    let closing = tokio::spawn(timeout(Duration::from_secs(2), c.disconnect()));
                    // Otherwise it goes on beside: writes are refused at once meanwhile.
                    if self.stop.is_cancelled() {
                        let _ = closing.await;
                    }
                }
                Err(e) => {
                    let e = format!("{e:#}");
                    if e != last_error {
                        log::warn!("{}: {e} (trying again every {} s)", self.name, RETRY.as_secs());
                        last_error = e;
                    }
                }
            }
            self.offline(tokio::time::sleep(RETRY)).await;
        }
        self.kept
    }

    /// Waits for `f`, refusing writes meanwhile. `None` when the link is to stop.
    async fn offline<T>(&mut self, f: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(f);
        let stop = self.stop.clone();
        loop {
            tokio::select! {
                _ = stop.cancelled() => return None,
                r = &mut f => return Some(r),
                Some(r) = self.rx.recv() => {
                    let e = format!("no connection to {}", self.name);
                    let _ = r.reply.send(Err(if r.keep {
                        self.keep(r.tag, r.op);
                        WriteError::Kept(e)
                    } else {
                        WriteError::Refused(e)
                    }));
                }
            }
        }
    }

    fn keep(&mut self, tag: usize, op: Op) {
        if let Some(p) = self.points.iter().find(|p| p.index == tag) {
            self.kept.retain(|k| k.node != p.node);
            self.kept.push(Kept { node: p.node.clone(), name: p.name.clone(), op });
        }
    }

    /// Exchanges values until the link is lost; returns why.
    async fn online(&mut self, c: &Connection) -> String {
        while let Some(k) = self.kept.first() {
            match self.write(c, &k.node, &k.name, &k.op).await {
                Err(WriteError::Unknown(e)) => return e,
                Err(e) => log::warn!("{}: a release write was dropped: {e}", self.name),
                Ok(()) => log::info!("{}: wrote a button's release held back while the link was lost", self.name),
            }
            self.kept.remove(0);
        }
        let nodes: Vec<NodeId> = self.points.iter().map(|p| p.node.clone()).collect();
        let mut tick = tokio::time::interval(self.update);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut first = true;
        let stop = self.stop.clone();
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => return "stopping".into(),
                Some(r) = self.rx.recv() => {
                    if Instant::now() > r.deadline && !r.keep {
                        let _ = r.reply.send(Err(WriteError::Refused(format!("{} is too slow: not written", self.name))));
                        continue;
                    }
                    let mut result = match self.points.iter().find(|p| p.index == r.tag) {
                        Some(p) => {
                            let result = self.write(c, &p.node, &p.name, &r.op).await;
                            // A script that reads the tag next gets what it wrote.
                            if let (Ok(()), Op::Set(v)) = (&result, &r.op) {
                                self.store.set_values([(p.index, to_json(v))].into_iter());
                            }
                            result
                        }
                        None => Err(WriteError::Refused("the tag is on another connection".into())),
                    };
                    let lost = match &result {
                        Err(WriteError::Unknown(e)) => Some(e.clone()),
                        _ => None,
                    };
                    if let Some(e) = lost.clone().filter(|_| r.keep) {
                        self.keep(r.tag, r.op);
                        result = Err(WriteError::Kept(e));
                    }
                    let _ = r.reply.send(result);
                    if let Some(e) = lost {
                        return e;
                    }
                    // Show the effect without waiting for the next read.
                    tick.reset_after(Duration::from_millis(20));
                }
                _ = tick.tick() => {
                    let values = match timeout(ANSWER, c.read_values(&nodes)).await {
                        Ok(Ok(v)) if v.len() == nodes.len() => v,
                        Ok(Ok(_)) => return "the server answered with the wrong number of values".into(),
                        Ok(Err(e)) => return format!("{e:#}"),
                        Err(_) => return format!("no answer within {ANSWER:?}"),
                    };
                    if first {
                        self.report(&values);
                    }
                    self.store.set_values(self.points.iter().zip(&values).map(|(p, v)| {
                        (p.index, v.value.as_ref().filter(|_| status(v).is_good()).and_then(to_json))
                    }));
                    if first {
                        self.store.set_connected(self.index, true);
                        first = false;
                    }
                }
            }
        }
    }

    /// Logs the tags that can't be read or have another type than in the project.
    fn report(&self, values: &[DataValue]) {
        for (p, v) in self.points.iter().zip(values) {
            if !status(v).is_good() {
                log::warn!("{}: tag {} ({}): {}", self.name, p.name, p.node, status(v));
                continue;
            }
            let there = v.value.as_ref().and_then(PlcType::of_variant);
            if there.map(PlcType::data_type_id) != Some(p.data_type.data_type_id()) {
                let there = there.map_or("another type".to_string(), |t| t.to_string());
                log::warn!("{}: tag {} is {} in the project, {there} in the PLC", self.name, p.name, p.data_type);
            }
        }
    }

    async fn write(&self, c: &Connection, node: &NodeId, name: &str, op: &Op) -> Result<(), WriteError> {
        let value = match op {
            Op::Set(v) => v.clone(),
            // From the PLC and not the store, which may be one read behind.
            Op::Invert => match timeout(ANSWER, c.read_values(std::slice::from_ref(node))).await {
                Ok(Ok(v)) => match v.first().and_then(|v| v.value.as_ref()) {
                    Some(Variant::Boolean(b)) => Variant::Boolean(!b),
                    _ => return Err(WriteError::Refused(format!("cannot read {}", name))),
                },
                _ => return Err(WriteError::Unknown(format!("cannot read {}", name))),
            },
        };
        match timeout(ANSWER, c.write_values(&[(node.clone(), value)])).await {
            Ok(Ok(s)) => match s.first() {
                Some(s) if s.is_good() => Ok(()),
                Some(s) => Err(WriteError::Refused(format!("the PLC refused {}: {s}", name))),
                None => Err(WriteError::Refused(format!("the PLC gave no answer for {}", name))),
            },
            Ok(Err(e)) => Err(WriteError::Unknown(format!("{}: {e:#}", name))),
            Err(_) => Err(WriteError::Unknown(format!("{}: no answer from the PLC", name))),
        }
    }
}

fn status(v: &DataValue) -> StatusCode {
    v.status.unwrap_or(StatusCode::Good)
}
