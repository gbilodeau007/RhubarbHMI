//! One key at a time. When drawing takes long, or the system hands keys over late, several
//! arrive together, and Studio would act on them in the order of its own code: "select all" and
//! "delete" would delete first, and two Tabs would count as one. So each pass gets one key, and
//! the next ones wait for the next pass, in their order. Text is the exception: what is typed in
//! one go stays together, or it would trail behind on a computer that draws slowly.
//! It works on the raw input, before egui moves the focus with Tab.

use egui::{Context, Event, Key, Plugin, RawInput, Ui};

/// More than this can't be typing; then nothing waits any longer.
const MOST: usize = 200;

#[derive(Default)]
pub struct OneKeyAtATime {
    later: Vec<Event>,
    down: Vec<Key>,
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

    fn input_hook(&mut self, _ctx: &Context, input: &mut RawInput) {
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
    use egui::Modifiers;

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
}
