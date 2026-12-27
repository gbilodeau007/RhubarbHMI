//! Undo and redo by project snapshots.

use hmi_core::Project;

/// Edits closer together than this (typing) are one step.
const TOGETHER: f64 = 1.0;
const MAX_STEPS: usize = 200;

pub struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
    last: Project,
    last_edit: f64,
}

impl History {
    pub fn new(p: &Project) -> Self {
        History { undo: Vec::new(), redo: Vec::new(), last: p.clone(), last_edit: f64::NEG_INFINITY }
    }

    /// Records `current` if it changed. `step`: as a step of its own.
    pub fn track(&mut self, current: &Project, now: f64, step: bool) {
        if *current == self.last {
            return;
        }
        let last = std::mem::replace(&mut self.last, current.clone());
        if step || now - self.last_edit > TOGETHER {
            self.undo.push(last);
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = if step { f64::NEG_INFINITY } else { now };
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, current: &mut Project) {
        if let Some(p) = self.undo.pop() {
            self.redo.push(std::mem::replace(current, p));
            self.moved(current);
        }
    }

    pub fn redo(&mut self, current: &mut Project) {
        if let Some(p) = self.redo.pop() {
            self.undo.push(std::mem::replace(current, p));
            self.moved(current);
        }
    }

    fn moved(&mut self, current: &Project) {
        self.last = current.clone();
        self.last_edit = f64::NEG_INFINITY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_is_one_step() {
        let mut p = Project::new("A");
        let mut h = History::new(&p);
        for (t, name) in [(0.0, "AB"), (0.2, "ABC")] {
            p.name = name.into();
            h.track(&p, t, false);
        }
        p.comment = "x".into();
        h.track(&p, 0.3, true);
        h.undo(&mut p);
        assert_eq!((p.name.as_str(), p.comment.as_str()), ("ABC", ""));
        h.undo(&mut p);
        assert_eq!(p.name, "A");
        assert!(!h.can_undo());
        h.redo(&mut p);
        h.redo(&mut p);
        assert_eq!(p.comment, "x");
    }
}
