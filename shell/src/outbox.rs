/// The writer's side of an event slot.
///
/// A slot keeps only the latest value, so a value written over before its reader took it is
/// lost. An event slot avoids that: each value gets a `seq`, the reader writes back the last
/// `seq` it took, and the writer keeps the values that are not out yet here. It writes the next
/// one only after the reader took the previous one.
use std::collections::VecDeque;

#[derive(Debug)]
pub struct Outbox<T> {
    queue: VecDeque<T>,
    /// The `seq` of the last value written, and of the last value the reader took.
    written: u64,
    taken: u64,
}

impl<T> Default for Outbox<T> {
    fn default() -> Self {
        Self { queue: VecDeque::new(), written: 0, taken: 0 }
    }
}

impl<T> Outbox<T> {
    pub fn push(&mut self, value: T) {
        self.queue.push_back(value);
    }

    /// The reader took the value with this `seq`.
    pub fn taken(&mut self, seq: u64) {
        self.taken = self.taken.max(seq);
    }

    /// The next value to write, with its `seq`, if the reader took the previous one.
    pub fn to_write(&mut self) -> Option<(u64, T)> {
        if self.taken < self.written {
            return None;
        }
        let value = self.queue.pop_front()?;
        self.written += 1;
        Some((self.written, value))
    }
}
