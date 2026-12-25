//! Undo and redo as snapshots.

/// More steps than anyone goes back; keeps long sessions small.
const MAX_STEPS: usize = 200;

pub struct History<T> {
    past: Vec<T>,
    /// Changes freely during a drag; `commit` makes it a step.
    pub now: T,
    committed: T,
    future: Vec<T>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(start: T) -> Self {
        Self {
            past: Vec::new(),
            now: start.clone(),
            committed: start,
            future: Vec::new(),
        }
    }

    /// Ends a change. Nothing is recorded when it had no effect.
    pub fn commit(&mut self) {
        if self.now == self.committed {
            return;
        }
        self.past
            .push(std::mem::replace(&mut self.committed, self.now.clone()));
        if self.past.len() > MAX_STEPS {
            self.past.remove(0);
        }
        self.future.clear();
    }

    /// Takes back what was not committed.
    pub fn revert(&mut self) {
        self.now = self.committed.clone();
    }

    pub fn undo(&mut self) {
        self.commit();
        if let Some(before) = self.past.pop() {
            self.future
                .push(std::mem::replace(&mut self.committed, before));
            self.now = self.committed.clone();
        }
    }

    pub fn redo(&mut self) {
        self.commit();
        if let Some(after) = self.future.pop() {
            self.past
                .push(std::mem::replace(&mut self.committed, after));
            self.now = self.committed.clone();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.now != self.committed
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(h: &mut History<i32>, value: i32) {
        h.now = value;
        h.commit();
    }

    #[test]
    fn steps_go_back_and_forth() {
        let mut h = History::new(0);
        assert!(!h.can_undo() && !h.can_redo());
        step(&mut h, 1);
        step(&mut h, 2);
        h.undo();
        assert_eq!(h.now, 1);
        h.undo();
        h.undo();
        assert_eq!(h.now, 0);
        h.redo();
        assert_eq!((h.now, h.can_undo(), h.can_redo()), (1, true, true));
        h.redo();
        h.redo();
        assert_eq!((h.now, h.can_redo()), (2, false));
    }

    #[test]
    fn a_new_change_drops_what_was_undone() {
        let mut h = History::new(0);
        step(&mut h, 1);
        h.undo();
        step(&mut h, 5);
        assert!(!h.can_redo());
        h.undo();
        assert_eq!(h.now, 0);
    }

    #[test]
    fn a_drag_is_one_step_and_no_change_is_none() {
        let mut h = History::new(0);
        (1..50).for_each(|v| h.now = v);
        h.commit();
        h.commit();
        h.undo();
        assert_eq!((h.now, h.can_undo()), (0, false));
        h.now = 7;
        h.undo();
        assert_eq!(h.now, 0, "an unfinished drag is undone first");
    }

    #[test]
    fn old_steps_are_forgotten() {
        let mut h = History::new(0);
        (1..=300).for_each(|v| step(&mut h, v));
        (0..300).for_each(|_| h.undo());
        assert_eq!(h.now, 300 - MAX_STEPS as i32);
    }
}
