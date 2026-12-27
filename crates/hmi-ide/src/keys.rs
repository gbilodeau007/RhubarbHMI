//! One key at a time. When drawing takes long, or the system hands keys over late, several
//! arrive together, and Studio would act on them in the order of its own code: "select all" and
//! "delete" would delete first. So each pass gets one key, and the next ones wait for the next
//! pass, in their order. It works on the raw input, before egui moves the focus with Tab.

use egui::{Context, Event, Key, Modifiers, Plugin, RawInput, Ui};

/// More than this can't be typing; then nothing waits any longer.
const MOST: usize = 200;

#[derive(Default)]
pub struct OneKeyAtATime {
    later: Vec<Event>,
}

#[derive(PartialEq)]
enum Press {
    Key(Key, Modifiers),
    Copy,
    Cut,
    Paste,
}

fn press(e: &Event) -> Option<Press> {
    match e {
        Event::Key { key, pressed: true, modifiers, .. } => Some(Press::Key(*key, *modifiers)),
        Event::Copy => Some(Press::Copy),
        Event::Cut => Some(Press::Cut),
        Event::Paste(_) => Some(Press::Paste),
        _ => None,
    }
}

/// What must keep its place among the keys. The mouse does not wait.
fn of_the_keyboard(e: &Event) -> bool {
    press(e).is_some() || matches!(e, Event::Key { .. } | Event::Text(_) | Event::Ime(_) | Event::ModifiersChanged(_))
}

/// Splits off what waits: all of the keyboard from the second key on. A key that is held down
/// repeats, and its repeats stay together: they must not pile up.
fn split(events: Vec<Event>) -> (Vec<Event>, Vec<Event>) {
    let (mut now, mut later) = (Vec::new(), Vec::new());
    let mut first = None;
    for e in events {
        if later.is_empty()
            && let Some(p) = press(&e)
        {
            match &first {
                None => first = Some(p),
                Some(f) if *f == p => {}
                Some(_) => {
                    later.push(e);
                    continue;
                }
            }
        }
        if !later.is_empty() && of_the_keyboard(&e) { later.push(e) } else { now.push(e) }
    }
    (now, later)
}

impl Plugin for OneKeyAtATime {
    fn debug_name(&self) -> &'static str {
        "one key at a time"
    }

    fn input_hook(&mut self, _ctx: &Context, input: &mut RawInput) {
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

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_second_key_waits_and_the_mouse_does_not() {
        let mouse = Event::PointerMoved(egui::pos2(1.0, 2.0));
        let text = Event::Text("a".into());
        let all = vec![key(Key::A, true), text.clone(), key(Key::A, false), key(Key::Delete, true), mouse.clone(), key(Key::Delete, false)];
        let (now, later) = split(all);
        assert_eq!(now, [key(Key::A, true), text, key(Key::A, false), mouse]);
        assert_eq!(later, [key(Key::Delete, true), key(Key::Delete, false)]);
    }

    #[test]
    fn a_key_held_down_does_not_pile_up() {
        let (now, later) = split(vec![key(Key::ArrowLeft, true); 5]);
        assert_eq!((now.len(), later.len()), (5, 0));
    }
}
