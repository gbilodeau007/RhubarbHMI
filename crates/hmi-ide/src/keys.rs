//! One key at a time. When drawing takes long, or the system hands keys over late, several
//! arrive together, and Studio would act on them in the order of its own code: "select all" and
//! "delete" would delete first, and two Tabs would count as one. So each pass gets one key, and
//! the next ones wait for the next pass, in their order. Text is the exception: what is typed in
//! one go stays together, or it would trail behind on a computer that draws slowly.
//! It works on the raw input, before egui moves the focus with Tab.

use egui::{Context, Event, Key, Modifiers, Plugin, RawInput, Ui, ViewportCommand};

/// More than this can't be typing; then nothing waits any longer.
const MOST: usize = 200;

#[derive(Default)]
pub struct OneKeyAtATime {
    later: Vec<Event>,
    down: Vec<Key>,
    missed: Missed,
}

/// Ctrl and Shift that are held down without the window system saying so.
#[derive(Default)]
struct Missed {
    ctrl: bool,
    shift: bool,
}

impl Missed {
    fn add_to(&self, m: Modifiers) -> Modifiers {
        Modifiers { ctrl: m.ctrl || self.ctrl, command: m.command || self.ctrl, shift: m.shift || self.shift, ..m }
    }

    /// Windows tells the keys and "Ctrl is down" separately, and just after a window came to the
    /// front the second can be missing: Ctrl+A then arrives as Ctrl, and a plain "a" with its
    /// text. The key itself is there, so what is missing can be added. True: paste was pressed.
    fn repair(&mut self, events: &mut Vec<Event>) -> bool {
        let mut paste = false;
        for mut e in std::mem::take(events) {
            match &mut e {
                // From here on the window system knows
                Event::ModifiersChanged(_) | Event::WindowFocused(_) => *self = Self::default(),
                Event::Key { key, pressed, modifiers, .. } => {
                    // That Ctrl was half of AltGr, which writes characters
                    if self.ctrl && *pressed && matches!(key, Key::AltLeft | Key::AltRight) {
                        self.ctrl = false;
                        events.push(Event::ModifiersChanged(self.add_to(*modifiers)));
                    }
                    let held = match key {
                        Key::ControlLeft | Key::ControlRight => Some((&mut self.ctrl, modifiers.ctrl)),
                        Key::ShiftLeft | Key::ShiftRight => Some((&mut self.shift, modifiers.shift)),
                        _ => None,
                    };
                    if let Some((missed, known)) = held {
                        let now = *pressed && !known && !modifiers.alt;
                        if *missed != now {
                            *missed = now;
                            events.push(Event::ModifiersChanged(self.add_to(*modifiers)));
                        }
                    }
                    *modifiers = self.add_to(*modifiers);
                    // The window system's part of egui makes these of the keys
                    if self.ctrl && *pressed && modifiers.command_only() {
                        match key {
                            Key::C => e = Event::Copy,
                            Key::X => e = Event::Cut,
                            Key::V => {
                                paste = true;
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                Event::Text(_) if self.ctrl => continue,
                _ => {}
            }
            events.push(e);
        }
        paste
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Press {
    /// Characters. The space bar also presses buttons, so it is a key.
    Text,
    Key,
    /// A key that is held down
    Repeat,
}

/// `before` and `after`: the events beside it. A key and its text come as two, one after the other.
fn press(before: Option<&Event>, e: &Event, after: Option<&Event>) -> Option<Press> {
    let text = |e: Option<&Event>| matches!(e, Some(Event::Text(t)) if !t.trim().is_empty());
    match e {
        Event::Key { pressed: true, .. } if text(after) => Some(Press::Text),
        Event::Key { pressed: true, repeat: true, .. } => Some(Press::Repeat),
        Event::Key { pressed: true, .. } | Event::Copy | Event::Cut | Event::Paste(_) => Some(Press::Key),
        // Of the key before it
        Event::Text(_) if matches!(before, Some(Event::Key { pressed: true, .. })) => None,
        Event::Text(_) => Some(Press::Text),
        _ => None,
    }
}

/// What must keep its place among the keys. The mouse does not wait.
fn of_the_keyboard(e: &Event) -> bool {
    matches!(
        e,
        Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_) | Event::Ime(_) | Event::ModifiersChanged(_)
    )
}

/// Splits off what waits: all of the keyboard from the second key on. The repeats of a key that
/// is held down stay with it: they must not pile up.
fn split(events: Vec<Event>) -> (Vec<Event>, Vec<Event>) {
    let mut last = None;
    let mut at = events.len();
    for (i, e) in events.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|i| events.get(i));
        let Some(p) = press(before, e, events.get(i + 1)) else { continue };
        let together = match last {
            None => true,
            Some(Press::Text) => p == Press::Text,
            Some(_) => p == Press::Repeat,
        };
        if !together {
            at = i;
            break;
        }
        last = Some(p);
    }
    let (mut now, mut later) = (Vec::new(), Vec::new());
    for (i, e) in events.into_iter().enumerate() {
        if i >= at && of_the_keyboard(&e) { later.push(e) } else { now.push(e) }
    }
    (now, later)
}

/// Marks the repeats of keys that are held down. The window system's part of egui leaves that to
/// egui, which does it only after this.
fn mark_repeats(events: &mut [Event], down: &mut Vec<Key>) {
    for e in events {
        match e {
            Event::Key { key, pressed: true, repeat, .. } => {
                *repeat = down.contains(key);
                if !*repeat {
                    down.push(*key);
                }
            }
            Event::Key { key, .. } => down.retain(|k| k != key),
            // Whoever has the keyboard now gets the releases
            Event::WindowFocused(_) => down.clear(),
            _ => {}
        }
    }
}

impl Plugin for OneKeyAtATime {
    fn debug_name(&self) -> &'static str {
        "one key at a time"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        if cfg!(windows) && self.missed.repair(&mut input.events) {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
        }
        mark_repeats(&mut input.events, &mut self.down);
        let mut events = std::mem::take(&mut self.later);
        events.append(&mut input.events);
        if events.len() > MOST {
            input.events = events;
            return;
        }
        (input.events, self.later) = split(events);
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        if !self.later.is_empty() {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool, repeat: bool) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_second_key_waits_and_the_mouse_does_not() {
        let mouse = Event::PointerMoved(egui::pos2(1.0, 2.0));
        let (tab, delete) = (|p| key(Key::Tab, p, false), |p| key(Key::Delete, p, false));
        let (now, later) = split(vec![tab(true), tab(false), delete(true), mouse.clone(), delete(false)]);
        assert_eq!(now, [tab(true), tab(false), mouse]);
        assert_eq!(later, [delete(true), delete(false)]);
        // The same key twice is two keys, too
        let (now, later) = split(vec![tab(true), tab(false), tab(true), tab(false)]);
        assert_eq!((now.len(), later.len()), (2, 2));
    }

    #[test]
    fn typed_text_stays_together() {
        let text = |t: &str| Event::Text(t.into());
        let ab = vec![key(Key::A, true, false), text("a"), key(Key::B, true, false), text("b"), key(Key::A, false, false), text("é")];
        let after = vec![key(Key::Tab, true, false), key(Key::Tab, false, false), key(Key::C, true, false), text("c")];
        let (now, later) = split([ab.clone(), after.clone()].concat());
        assert_eq!((now, later), (ab, after.clone()));
        // The next field gets its text only after the Tab
        let (now, later) = split(after);
        assert_eq!((now.len(), later.len()), (2, 2));
        // The space bar with its text
        let (now, later) = split(vec![key(Key::Space, true, false), text(" "), key(Key::Tab, true, false)]);
        assert_eq!((now.len(), later.len()), (2, 1));
    }

    #[test]
    fn a_key_held_down_does_not_pile_up() {
        // As they come from the window: none is marked
        let (press, release) = (key(Key::ArrowLeft, true, false), key(Key::ArrowLeft, false, false));
        let mut down = Vec::new();
        let mut held = vec![press.clone(); 5];
        mark_repeats(&mut held, &mut down);
        let (now, later) = split(held);
        assert_eq!((now.len(), later.len()), (5, 0));
        // Still down in the next pass; then let go and pressed again
        let mut more = vec![press.clone(), press.clone(), release, press];
        mark_repeats(&mut more, &mut down);
        let (now, later) = split(more);
        assert_eq!((now.len(), later.len()), (3, 1));
    }

    #[test]
    fn ctrl_that_windows_did_not_tell_is_added() {
        let ctrl = |p| key(Key::ControlLeft, p, false);
        let with = |k, p| Event::Key { key: k, physical_key: None, pressed: p, repeat: false, modifiers: Modifiers::CTRL | Modifiers::COMMAND };
        let held = Modifiers::CTRL | Modifiers::COMMAND;
        // As a GitHub Windows PC sent Ctrl+A
        let mut missed = Missed::default();
        let mut events = vec![ctrl(true), key(Key::A, true, false), Event::Text("a".into()), key(Key::A, false, false)];
        assert!(!missed.repair(&mut events));
        assert_eq!(events, [Event::ModifiersChanged(held), with(Key::ControlLeft, true), with(Key::A, true), with(Key::A, false)]);
        // Let go in a later pass; then a plain key is plain
        let mut events = vec![ctrl(false), key(Key::A, true, false), Event::Text("a".into())];
        let after = [&[Event::ModifiersChanged(Modifiers::NONE)], &events[..]].concat();
        missed.repair(&mut events);
        assert_eq!(events, after);
        // Copy, and paste, which needs the clipboard
        let mut events = vec![ctrl(true), key(Key::C, true, false), Event::Text("c".into()), key(Key::V, true, false), Event::Text("v".into())];
        assert!(missed.repair(&mut events));
        assert_eq!(events[2..], [Event::Copy]);
        // The window is left with Ctrl down
        let mut events = vec![Event::WindowFocused(false), Event::Text("a".into())];
        missed.repair(&mut events);
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn alt_gr_still_writes() {
        // Windows sends it as Ctrl and Alt; mostly the window system hides that Ctrl
        let mut events =
            vec![key(Key::ControlLeft, true, false), key(Key::AltRight, true, false), key(Key::Q, true, false), Event::Text("@".into())];
        let typed = events[2..].to_vec();
        Missed::default().repair(&mut events);
        assert_eq!(events[events.len() - 2..], typed);
    }

    #[test]
    fn what_windows_told_stays_as_it_is() {
        let held = Modifiers::CTRL | Modifiers::COMMAND;
        let k = |key, pressed, modifiers| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let ctrl_a = vec![
            Event::ModifiersChanged(held),
            k(Key::ControlLeft, true, held),
            k(Key::A, true, held),
            k(Key::A, false, held),
            Event::ModifiersChanged(Modifiers::NONE),
            k(Key::ControlLeft, false, Modifiers::NONE),
        ];
        let alt_gr = vec![k(Key::ControlLeft, true, Modifiers::ALT), k(Key::Q, true, Modifiers::NONE), Event::Text("@".into())];
        for events in [ctrl_a, alt_gr] {
            let mut repaired = events.clone();
            Missed::default().repair(&mut repaired);
            assert_eq!(repaired, events);
        }
    }
}
