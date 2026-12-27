//! The tags' latest values, shared by the OPC UA links (which fill it) and the
//! browsers' connections (which send what changed).

use pi_opcua::opcua::types::Variant;
use serde_json::{Map, Value, json};
use std::sync::Mutex;
use tokio::sync::watch;

pub struct Store {
    inner: Mutex<Inner>,
    /// The version of the last change.
    notify: watch::Sender<u64>,
}

struct Inner {
    version: u64,
    tags: Vec<Entry>,
    links: Vec<Entry>,
}

struct Entry {
    name: String,
    /// For a tag its value, for a link whether it is connected.
    value: Value,
    good: bool,
    version: u64,
}

impl Store {
    pub fn new(tags: impl Iterator<Item = String>, links: impl Iterator<Item = String>) -> Store {
        let entry = |value: Value| move |name| Entry { name, value: value.clone(), good: false, version: 1 };
        Store {
            inner: Mutex::new(Inner {
                version: 1,
                tags: tags.map(entry(Value::Null)).collect(),
                links: links.map(entry(Value::Bool(false))).collect(),
            }),
            notify: watch::Sender::new(1),
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.notify.subscribe()
    }

    /// Stores tags' values (by index); `None` keeps the last value but marks it bad.
    pub fn set_values(&self, values: impl Iterator<Item = (usize, Option<Value>)>) {
        self.change(|n, next| {
            let mut changed = false;
            for (i, v) in values {
                let e = &mut n.tags[i];
                let good = v.is_some();
                let v = v.unwrap_or_else(|| e.value.clone());
                if e.good != good || e.value != v {
                    (e.value, e.good, e.version) = (v, good, next);
                    changed = true;
                }
            }
            changed
        });
    }

    /// A tag's value (by index), if it has one now.
    pub fn get(&self, tag: usize) -> Option<Value> {
        self.inner.lock().unwrap().tags.get(tag).filter(|t| t.good).map(|t| t.value.clone())
    }

    pub fn all_connected(&self) -> bool {
        self.inner.lock().unwrap().links.iter().all(|l| l.value == Value::Bool(true))
    }

    /// The connections and whether each is up.
    pub fn links(&self) -> Map<String, Value> {
        self.inner.lock().unwrap().links.iter().map(|l| (l.name.clone(), l.value.clone())).collect()
    }

    pub fn set_connected(&self, link: usize, on: bool) {
        self.change(|n, next| {
            let e = &mut n.links[link];
            let changed = e.value != Value::Bool(on);
            if changed {
                (e.value, e.version) = (Value::Bool(on), next);
            }
            changed
        });
    }

    fn change(&self, f: impl FnOnce(&mut Inner, u64) -> bool) {
        let mut n = self.inner.lock().unwrap();
        let next = n.version + 1;
        if f(&mut n, next) {
            n.version = next;
            // Under the lock, so versions are announced in order.
            self.notify.send_replace(next);
        }
    }

    /// The message with what changed after `since`, and the version it brings one to.
    pub fn changes(&self, since: u64) -> (u64, Value) {
        let n = self.inner.lock().unwrap();
        let mut tags = Map::new();
        for t in n.tags.iter().filter(|t| t.version > since) {
            tags.insert(t.name.clone(), json!({ "v": t.value, "ok": t.good }));
        }
        let mut links = Map::new();
        for l in n.links.iter().filter(|l| l.version > since) {
            links.insert(l.name.clone(), l.value.clone());
        }
        (n.version, json!({ "type": "values", "tags": tags, "links": links }))
    }
}

/// A stored value as a number; a Bool as 0 or 1.
pub fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        // Those JSON can't hold are text.
        Value::String(s) => s.parse().ok(),
        v => v.as_f64(),
    }
    .filter(|x: &f64| x.is_finite())
}

/// A PLC value for the browser. `None` for types a tag can't have.
pub fn to_json(v: &Variant) -> Option<Value> {
    // JavaScript numbers are exact up to 2^53: larger ones go as text.
    const EXACT: i128 = 1 << 53;
    let int = |n: i128| if n.abs() <= EXACT { json!(n as i64) } else { json!(n.to_string()) };
    let float = |x: f64| if x.is_finite() { json!(x) } else { json!(x.to_string()) };
    Some(match v {
        Variant::Boolean(b) => json!(b),
        Variant::SByte(n) => int(*n as i128),
        Variant::Byte(n) => int(*n as i128),
        Variant::Int16(n) => int(*n as i128),
        Variant::UInt16(n) => int(*n as i128),
        Variant::Int32(n) => int(*n as i128),
        Variant::UInt32(n) => int(*n as i128),
        Variant::Int64(n) => int(*n as i128),
        Variant::UInt64(n) => int(*n as i128),
        // Through text, so that 0.1 stays 0.1 and not 0.10000000149011612.
        Variant::Float(x) => float(x.to_string().parse().unwrap_or(*x as f64)),
        Variant::Double(x) => float(*x),
        Variant::String(s) => json!(s.as_ref()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_their_digits() {
        assert_eq!(to_json(&Variant::Float(0.1)), Some(json!(0.1)));
        assert_eq!(to_json(&Variant::Float(f32::NAN)), Some(json!("NaN")));
        assert_eq!(to_json(&Variant::UInt64(u64::MAX)), Some(json!("18446744073709551615")));
        assert_eq!(to_json(&Variant::Int64(-5)), Some(json!(-5)));
    }

    #[test]
    fn only_changes_are_sent() {
        let s = Store::new(["a", "b"].map(String::from).into_iter(), ["plc".to_string()].into_iter());
        let (v0, all) = s.changes(0);
        assert_eq!(all["tags"].as_object().unwrap().len(), 2);
        s.set_values([(0, Some(json!(1))), (1, None)].into_iter());
        let (v1, m) = s.changes(v0);
        assert_eq!(m["tags"], json!({ "a": { "v": 1, "ok": true } }));
        // The link is lost: the last value stays, marked bad.
        s.set_values([(0, None)].into_iter());
        let (v2, m) = s.changes(v1);
        assert_eq!(m["tags"], json!({ "a": { "v": 1, "ok": false } }));
        s.set_values([(0, None)].into_iter());
        assert_eq!(s.changes(v2).0, v2);
    }
}
