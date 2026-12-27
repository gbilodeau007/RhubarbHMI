//! Values without a PLC, for the IDE's preview: tags that the screens write keep what
//! was written, the others move by themselves.

use crate::link::{Op, Request, Writer};
use crate::store::{Store, to_json};
use hmi_core::{Connection, Kind, PlcType, Project};
use pi_opcua::opcua::types::Variant;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct SimTag {
    index: usize,
    data_type: PlcType,
    /// The range it moves in; `None` if it only changes when written.
    moves: Option<(f64, f64)>,
    value: Variant,
}

pub fn new(
    link: usize,
    connection: &Connection,
    project: &Project,
    store: Arc<Store>,
    stop: CancellationToken,
) -> (impl Future<Output = ()> + Send + use<>, Writer) {
    let mut tags: Vec<SimTag> = project
        .tags
        .iter()
        .enumerate()
        .filter(|(_, t)| t.connection == connection.name)
        .map(|(index, t)| {
            let (written, start, range) = usage(project, &t.name);
            let value = if written { t.data_type.from_f64(start) } else { t.data_type.default_value() };
            let value = if t.data_type == PlcType::String { Variant::String("Text".into()) } else { value };
            SimTag { index, data_type: t.data_type, moves: (!written).then_some(range), value }
        })
        .collect();
    let (tx, mut rx) = mpsc::channel::<Request>(64);
    let run = async move {
        let publish = |tags: &[SimTag]| store.set_values(tags.iter().map(|t| (t.index, to_json(&t.value))));
        publish(&tags);
        store.set_connected(link, true);
        let started = tokio::time::Instant::now();
        let mut tick = tokio::time::interval(Duration::from_millis(200));
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                Some(r) = rx.recv() => {
                    if let Some(t) = tags.iter_mut().find(|t| t.index == r.tag) {
                        t.value = match (r.op, &t.value) {
                            (Op::Set(v), _) => v,
                            (Op::Invert, Variant::Boolean(b)) => Variant::Boolean(!b),
                            (Op::Invert, v) => v.clone(),
                        };
                    }
                    publish(&tags);
                    let _ = r.reply.send(Ok(()));
                }
                _ = tick.tick() => {
                    let t = started.elapsed().as_secs_f64();
                    for tag in &mut tags {
                        if let Some(range) = tag.moves {
                            step(tag, range, t);
                        }
                    }
                }
            }
            publish(&tags);
        }
    };
    (run, Writer(tx))
}

fn step(tag: &mut SimTag, (lo, hi): (f64, f64), t: f64) {
    match tag.data_type {
        PlcType::String => {}
        PlcType::Bool => tag.value = Variant::Boolean(t % 4.0 >= 2.0),
        ty => {
            // Up and down in 10 s.
            let x = lo + (hi - lo) * (0.5 - 0.5 * (t * std::f64::consts::TAU / 10.0).cos());
            tag.value = ty.from_f64(x);
        }
    }
}

/// Whether the screens or scripts write a tag, the value it starts with then, and the range the
/// screens show it in.
fn usage(p: &Project, tag: &str) -> (bool, f64, (f64, f64)) {
    let (written, mut start, mut range) = (p.tag_written(tag), 0.0, None);
    for o in p.screens.iter().flat_map(|s| &s.objects) {
        match &o.kind {
            Kind::IoField(f) if f.tag == tag && o.kind.is_input() => {
                start = 0.0_f64.max(f.min.unwrap_or(0.0)).min(f.max.unwrap_or(f64::MAX));
            }
            Kind::Slider(s) if s.tag == tag => start = s.min.max(0.0).min(s.max),
            Kind::Bar(b) if b.tag == tag => range = range.or(Some((b.min, b.max))),
            Kind::Gauge(g) if g.tag == tag => range = range.or(Some((g.min, g.max))),
            Kind::Trend(t) if t.pens.iter().any(|p| p.tag == tag) => range = range.or(Some((t.min, t.max))),
            _ => {}
        }
        range = range.or(o.animations.tags().into_iter().find(|(t, _)| *t == tag).map(|(_, r)| r));
    }
    // Across its limit, so that an alarm comes and goes.
    let limit = p.alarms.iter().find(|a| a.tag == tag && a.when.compares()).map(|a| {
        let far = (a.limit.abs() * 0.2).max(a.deadband * 2.0).max(1.0);
        (a.limit - far, a.limit + far)
    });
    (written, start, range.or(limit).unwrap_or((0.0, 100.0)))
}
