//! Records the curves of the trends from the start on, so that a screen shows the past
//! as soon as it opens.
//!
//! Each trend is kept in as many steps as its curves have use for on the screen, with
//! the lowest and highest value of each step: short peaks are not lost.

use crate::store::number;
use crate::web::App;
use hmi_core::{Kind, Project};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};

const STEPS: u64 = 500;
const MIN_STEP: u64 = 200;
/// After a longer pause than this nobody knows what the values were.
const PAUSE: u64 = 3000;

pub struct History {
    /// Times are milliseconds from here: the computer's clock may be set meanwhile.
    start: Instant,
    pub trends: Vec<Trend>,
    /// Counts the steps recorded.
    notify: watch::Sender<u64>,
}

pub struct Trend {
    pub screen: String,
    pub object: String,
    tags: Vec<Option<usize>>,
    /// Length of a step in ms
    step: u64,
    /// How many steps are kept: one more than fits, for the line at the left edge.
    keep: usize,
    data: Mutex<Data>,
}

/// First, lowest, highest and last value
type Span = [f64; 4];

struct Data {
    /// When the current step ends
    end: u64,
    current: Vec<Option<Span>>,
    /// Finished steps, each with its end
    done: VecDeque<(u64, Vec<Option<Span>>)>,
}

impl Trend {
    fn new(screen: &str, object: &str, seconds: u32, tags: Vec<Option<usize>>) -> Trend {
        let step = (seconds as u64 * 1000 / STEPS).max(MIN_STEP);
        let data = Data { end: step, current: vec![None; tags.len()], done: VecDeque::new() };
        Trend { screen: screen.into(), object: object.into(), tags, step, keep: (seconds as u64 * 1000).div_ceil(step) as usize + 1, data: Mutex::new(data) }
    }

    /// Notes the values at a time. Whether a step was finished.
    fn record(&self, now: u64, values: &[Option<f64>]) -> bool {
        let mut d = self.data.lock().unwrap();
        let finished = now >= d.end;
        if finished {
            let end = d.end;
            let done = std::mem::replace(&mut d.current, vec![None; values.len()]);
            d.done.push_back((end, done));
            d.end += self.step;
            if now >= d.end {
                // The computer was busy, or slept.
                let end = now - now % self.step;
                if now - d.end > PAUSE {
                    d.done.push_back((end, vec![None; values.len()]));
                }
                d.end = end + self.step;
            }
            while d.done.len() > self.keep {
                d.done.pop_front();
            }
        }
        for (s, v) in d.current.iter_mut().zip(values) {
            match (s.as_mut(), v) {
                (Some(s), Some(v)) => *s = [s[0], s[1].min(*v), s[2].max(*v), *v],
                (None, Some(v)) => *s = Some([*v; 4]),
                (_, None) => {}
            }
        }
        finished
    }
}

impl History {
    pub fn new(project: &Project) -> History {
        let mut trends = Vec::new();
        for s in &project.screens {
            for o in &s.objects {
                if let Kind::Trend(t) = &o.kind {
                    let tags = t.pens.iter().map(|p| project.tag_index(&p.tag)).collect();
                    trends.push(Trend::new(&s.name, &o.name, t.seconds, tags));
                }
            }
        }
        History { start: Instant::now(), trends, notify: watch::Sender::new(0) }
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.notify.subscribe()
    }

    /// The message with a trend's steps that end after `since`, and the end of the last.
    /// `since`: `None` for a browser that has none yet.
    pub fn changes(&self, trend: usize, since: Option<u64>) -> (u64, Option<Value>) {
        let t = &self.trends[trend];
        let d = t.data.lock().unwrap();
        let last = d.done.back().map_or(0, |(end, _)| *end);
        let from = since.unwrap_or(0);
        if since == Some(last) {
            return (last, None);
        }
        let add: Vec<Value> = d.done.iter().filter(|(end, _)| *end > from).map(|(end, v)| json!([end, v])).collect();
        let m = json!({
            "type": "trend", "screen": t.screen, "object": t.object, "first": since.is_none(), "add": add,
            "step": t.step, "now": self.start.elapsed().as_millis() as u64, "clock": crate::alarms::clock(),
        });
        (last, Some(m))
    }
}

/// Records until the project stops.
pub async fn run(app: Arc<App>) {
    let h = &app.history;
    if h.trends.is_empty() {
        return;
    }
    let mut changed = app.store.subscribe();
    let mut tick = tokio::time::interval(Duration::from_millis(MIN_STEP / 2));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = app.stop.cancelled() => return,
            r = changed.changed() => if r.is_err() { return },
            _ = tick.tick() => {}
        }
        let now = h.start.elapsed().as_millis() as u64;
        let mut finished = false;
        for t in &h.trends {
            let values: Vec<_> = t.tags.iter().map(|i| app.store.get((*i)?).as_ref().and_then(number)).collect();
            finished |= t.record(now, &values);
        }
        if finished {
            h.notify.send_modify(|n| *n += 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_keep_peaks_and_gaps() {
        let t = Trend::new("S", "T", 100, vec![Some(0)]);
        assert_eq!(t.step, 200);
        for (at, v) in [(0, Some(1.0)), (50, Some(9.0)), (100, Some(2.0)), (200, Some(2.0)), (300, None), (400, None), (450, None)] {
            t.record(at, &[v]);
        }
        // Asleep for a while
        t.record(9010, &[Some(3.0)]);
        // Only busy
        t.record(9810, &[Some(4.0)]);
        t.record(10000, &[Some(3.0)]);
        let d = t.data.lock().unwrap();
        let done: Vec<_> = d.done.iter().map(|(end, v)| (*end, v[0])).collect();
        assert_eq!(done, [(200, Some([1.0, 1.0, 9.0, 2.0])), (400, Some([2.0; 4])), (600, None), (9000, None), (9200, Some([3.0; 4])), (10000, Some([4.0; 4]))]);
    }

    #[test]
    fn only_what_fits_is_kept_and_sent_once() {
        let t = Trend::new("S", "T", 10, vec![Some(0)]);
        for i in 0..2000 {
            t.record(i * 200, &[Some(i as f64)]);
        }
        assert_eq!(t.data.lock().unwrap().done.len(), 51);
        let h = History { start: Instant::now(), trends: vec![t], notify: watch::Sender::new(0) };
        let (last, m) = h.changes(0, None);
        assert_eq!(m.unwrap()["add"].as_array().unwrap().len(), 51);
        assert_eq!(h.changes(0, Some(last)), (last, None));
        assert_eq!(h.changes(0, Some(last - 400)).1.unwrap()["add"].as_array().unwrap().len(), 2);
    }
}
