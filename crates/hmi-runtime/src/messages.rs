//! The runtime's last log lines, for the operator window.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const KEPT: usize = 200;
/// How far back a repeated one is looked for: several PLCs can be off.
const REPEATS: usize = 10;

pub struct Message {
    /// Milliseconds since 1970.
    pub time: u64,
    pub level: Level,
    pub text: String,
}

static LAST: Mutex<VecDeque<Message>> = Mutex::new(VecDeque::new());

struct Keeping(env_logger::Logger);

impl Log for Keeping {
    fn enabled(&self, m: &Metadata) -> bool {
        self.0.enabled(m)
    }

    fn log(&self, r: &Record) {
        if self.0.matches(r) {
            let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            add(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), Message { time, level: r.level(), text: r.args().to_string() });
            self.0.log(r);
        }
    }

    fn flush(&self) {
        self.0.flush();
    }
}

/// One that repeats, such as for a PLC that is off, stands there once, with its last time:
/// else it would push out all others.
fn add(last: &mut VecDeque<Message>, m: Message) {
    if let Some(i) = last.iter().rev().take(REPEATS).position(|o| o.text == m.text) {
        last.remove(last.len() - 1 - i);
    } else if last.len() >= KEPT {
        last.pop_front();
    }
    last.push_back(m);
}

/// Uses this logger, and keeps what it writes.
pub fn keep(logger: env_logger::Logger) {
    let level: LevelFilter = logger.filter();
    if log::set_boxed_logger(Box::new(Keeping(logger))).is_ok() {
        log::set_max_level(level);
    }
}

pub fn last<T>(f: impl Fn(&Message) -> T) -> Vec<T> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).iter().map(f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_ones_stand_there_once() {
        let mut last = VecDeque::new();
        let mut now = 0;
        let mut say = |text: &str| {
            now += 1;
            add(&mut last, Message { time: now, level: Level::Info, text: text.into() });
        };
        say("started");
        for _ in 0..500 {
            say("PLC_1 is off");
            say("PLC_2 is off");
        }
        let texts: Vec<_> = last.iter().map(|m| (m.time, &*m.text)).collect();
        assert_eq!(texts, [(1, "started"), (1000, "PLC_1 is off"), (1001, "PLC_2 is off")]);
        for i in 0..2 * KEPT {
            add(&mut last, Message { time: 0, level: Level::Info, text: i.to_string() });
        }
        assert_eq!(last.len(), KEPT);
    }
}
