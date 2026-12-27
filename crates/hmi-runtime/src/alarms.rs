//! Watches the project's alarms, whether a browser is open or not.

use crate::store::number;
use crate::web::App;
use hmi_core::{Alarm, Class};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use tokio::time::Instant;

/// What happened, kept for the list's log.
const LOG: usize = 200;

pub struct Alarms {
    inner: Mutex<Inner>,
    /// The version of the last change.
    notify: watch::Sender<u64>,
}

struct Inner {
    version: u64,
    states: Vec<State>,
    /// The number of the next occurrence.
    next: u64,
    log: VecDeque<Entry>,
}

#[derive(Default)]
struct State {
    /// The condition is met, and was for its delay.
    on: bool,
    /// Since when it is met, while the delay runs.
    since: Option<Instant>,
    /// The tag has a value.
    known: bool,
    shown: Option<Shown>,
}

/// An alarm in the list.
struct Shown {
    /// Each time an alarm comes it is another one, so nobody acknowledges one unseen.
    id: u64,
    came: u64,
    acked: bool,
}

struct Entry {
    version: u64,
    time: u64,
    alarm: usize,
    what: &'static str,
}

/// Milliseconds since 1970.
pub fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

impl Alarms {
    pub fn new(count: usize) -> Alarms {
        let states = std::iter::repeat_with(State::default).take(count).collect();
        // Version 1, so that a browser that has seen nothing gets the empty list.
        Alarms { inner: Mutex::new(Inner { version: 1, states, next: 1, log: VecDeque::new() }), notify: watch::Sender::new(1) }
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.notify.subscribe()
    }

    fn change(&self, f: impl FnOnce(&mut Inner) -> bool) {
        let mut n = self.inner.lock().unwrap();
        n.version += 1;
        if f(&mut n) {
            self.notify.send_replace(n.version);
        } else {
            n.version -= 1;
        }
    }

    /// Compares every alarm with its tag's value. Returns when to look again although
    /// no value changes: at the end of a delay.
    fn check(&self, alarms: &[Alarm], values: &[Option<f64>], now: Instant, time: u64) -> Option<Instant> {
        let mut due = None;
        self.change(|n| {
            let mut changed = false;
            for (i, (a, v)) in alarms.iter().zip(values).enumerate() {
                let s = &mut n.states[i];
                changed |= s.known != v.is_some();
                s.known = v.is_some();
                // Without a value nobody knows: it stays as it is.
                let Some(v) = v else {
                    s.since = None;
                    continue;
                };
                if !a.met(*v, s.on) {
                    s.since = None;
                    if std::mem::take(&mut s.on) {
                        s.shown.take_if(|s| s.acked);
                        n.add(i, "gone", time);
                        changed = true;
                    }
                } else if !s.on {
                    let end = *s.since.get_or_insert(now) + Duration::from_millis(a.delay_ms as u64);
                    if now < end {
                        due = Some(due.map_or(end, |d: Instant| d.min(end)));
                        continue;
                    }
                    s.on = true;
                    s.since = None;
                    s.shown = Some(Shown { id: n.next, came: time, acked: a.class == Class::Warning });
                    n.next += 1;
                    n.add(i, "came", time);
                    changed = true;
                }
            }
            changed
        });
        due
    }

    /// Acknowledges the occurrences with these numbers.
    pub fn acknowledge(&self, ids: &[u64], time: u64) {
        self.change(|n| {
            let mut changed = false;
            for i in 0..n.states.len() {
                let s = &mut n.states[i];
                let Some(shown) = s.shown.as_mut().filter(|s| !s.acked && ids.contains(&s.id)) else { continue };
                shown.acked = true;
                if !s.on {
                    s.shown = None;
                }
                n.add(i, "acknowledged", time);
                changed = true;
            }
            changed
        });
    }

    /// The message with the alarms there are now and what happened after version
    /// `since`, and the version it brings one to.
    pub fn changes(&self, alarms: &[Alarm], since: u64) -> (u64, Value) {
        let n = self.inner.lock().unwrap();
        let mut now: Vec<Value> = Vec::new();
        for (a, s) in alarms.iter().zip(&n.states) {
            if let Some(o) = &s.shown {
                now.push(json!({
                    "id": o.id, "text": a.text, "class": a.class, "came": o.came,
                    "on": s.on, "acked": o.acked, "known": s.known,
                }));
            }
        }
        // The newest first
        now.sort_by_key(|a| std::cmp::Reverse(a["id"].as_u64()));
        let log: Vec<Value> = n
            .log
            .iter()
            .filter(|e| e.version > since)
            .map(|e| json!({ "time": e.time, "what": e.what, "text": alarms[e.alarm].text, "class": alarms[e.alarm].class }))
            .collect();
        let blind = n.states.iter().filter(|s| !s.known).count();
        (n.version, json!({ "type": "alarms", "first": since == 0, "now": now, "log": log, "blind": blind }))
    }
}

impl Inner {
    fn add(&mut self, alarm: usize, what: &'static str, time: u64) {
        if self.log.len() == LOG {
            self.log.pop_front();
        }
        self.log.push_back(Entry { version: self.version, time, alarm, what });
    }
}

/// Watches the alarms until the project stops.
pub async fn run(app: Arc<App>) {
    let alarms = &app.project.alarms;
    if alarms.is_empty() {
        return;
    }
    let tags: Vec<Option<usize>> = alarms.iter().map(|a| app.project.tag_index(&a.tag)).collect();
    let mut changed = app.store.subscribe();
    let mut logged = app.alarms.changes(alarms, 0).0;
    loop {
        let values: Vec<_> = tags.iter().map(|t| app.store.get((*t)?).as_ref().and_then(number)).collect();
        let due = app.alarms.check(alarms, &values, Instant::now(), clock());
        let (version, m) = app.alarms.changes(alarms, logged);
        logged = version;
        for e in m["log"].as_array().into_iter().flatten() {
            log::info!("alarm {}: {}", e["what"].as_str().unwrap_or_default(), e["text"].as_str().unwrap_or_default());
        }
        let wait = async {
            match due {
                Some(t) => tokio::time::sleep_until(t).await,
                None => std::future::pending().await,
            }
        };
        let mut acked = app.alarms.subscribe();
        tokio::select! {
            _ = app.stop.cancelled() => return,
            r = changed.changed() => if r.is_err() { return },
            // For the log
            _ = acked.changed() => {}
            _ = wait => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hmi_core::When;

    fn alarm(class: Class, delay_ms: u32) -> Alarm {
        Alarm { text: "T".into(), class, delay_ms, when: When::Above, limit: 10.0, ..Default::default() }
    }

    /// `on`, `acked` of the alarms in the list, and what the log says
    fn look(a: &Alarms, list: &[Alarm]) -> (Vec<(bool, bool)>, Vec<String>) {
        let m = a.changes(list, 0).1;
        let now = m["now"].as_array().unwrap().iter().map(|a| (a["on"] == true, a["acked"] == true)).collect();
        (now, m["log"].as_array().unwrap().iter().map(|e| e["what"].as_str().unwrap().to_string()).collect())
    }

    #[test]
    fn an_error_waits_for_the_operator() {
        let list = [alarm(Class::Error, 0)];
        let a = Alarms::new(1);
        let set = |v: Option<f64>| a.check(&list, &[v], Instant::now(), 5);
        set(Some(5.0));
        assert_eq!(look(&a, &list).0, []);
        set(Some(11.0));
        assert_eq!(look(&a, &list).0, [(true, false)]);
        set(Some(5.0));
        assert_eq!(look(&a, &list).0, [(false, false)], "gone, but nobody saw it");
        // It comes again before the operator's click for the first one arrives.
        set(Some(11.0));
        a.acknowledge(&[1], 6);
        assert_eq!(look(&a, &list).0, [(true, false)]);
        a.acknowledge(&[2], 6);
        assert_eq!(look(&a, &list).0, [(true, true)]);
        // The link is lost: it stays.
        set(None);
        assert_eq!(look(&a, &list).0, [(true, true)]);
        assert_eq!(a.changes(&list, 0).1["blind"], 1);
        set(Some(5.0));
        assert_eq!(look(&a, &list), (vec![], ["came", "gone", "came", "acknowledged", "gone"].map(String::from).to_vec()));
        let v = a.changes(&list, 0).0;
        set(Some(5.0));
        assert_eq!(a.changes(&list, 0).0, v, "nothing new");
        assert_eq!(a.changes(&list, v).1["log"], json!([]));
    }

    #[test]
    fn warnings_and_delays() {
        let list = [alarm(Class::Warning, 1000)];
        let a = Alarms::new(1);
        let start = Instant::now();
        let at = |ms: u64, v: f64| a.check(&list, &[Some(v)], start + Duration::from_millis(ms), 5);
        assert_eq!(at(0, 11.0), Some(start + Duration::from_secs(1)));
        assert_eq!(at(500, 5.0), None);
        at(900, 11.0);
        at(1500, 11.0);
        assert_eq!(look(&a, &list).0, [], "the delay started again");
        assert_eq!(at(1900, 11.0), None);
        assert_eq!(look(&a, &list).0, [(true, true)]);
        at(2000, 5.0);
        assert_eq!(look(&a, &list).0, []);
    }
}
