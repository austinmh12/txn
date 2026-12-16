//! Keeps settings saves in order.
//!
//! Every change on the Settings page saves the whole
//! [`txn_core::UserSettings`]. Two saves running at once could reach the
//! server in either order and leave the older one stored, so only one runs
//! at a time; changes made meanwhile wait, and only the newest waiting one is
//! sent (it already contains the earlier ones).

/// One save in flight at most, plus the newest change waiting behind it.
#[derive(Debug, Clone)]
pub struct SaveQueue<T> {
    in_flight: bool,
    waiting: Option<T>,
}

impl<T> Default for SaveQueue<T> {
    fn default() -> Self {
        Self {
            in_flight: false,
            waiting: None,
        }
    }
}

impl<T> SaveQueue<T> {
    /// A new change: returns it when it should be sent now, or keeps it
    /// (replacing any older waiting change) until the running save finishes.
    pub fn push(&mut self, value: T) -> Option<T> {
        if self.in_flight {
            self.waiting = Some(value);
            None
        } else {
            self.in_flight = true;
            Some(value)
        }
    }

    /// Whether a save is running or waiting (settings from the server must
    /// not overwrite what the user just changed).
    pub const fn is_busy(&self) -> bool {
        self.in_flight
    }

    /// The running save finished: returns the waiting change to send next,
    /// if any.
    pub fn finished(&mut self) -> Option<T> {
        let next = self.waiting.take();
        self.in_flight = next.is_some();
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_queue_is_not_busy() {
        assert!(!SaveQueue::<u8>::default().is_busy());
    }

    #[test]
    fn a_running_save_is_busy() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        assert!(queue.is_busy());
    }

    #[test]
    fn a_finished_save_is_not_busy() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        queue.finished();
        assert!(!queue.is_busy());
    }

    #[test]
    fn first_change_is_sent_at_once() {
        assert_eq!(SaveQueue::default().push(1), Some(1));
    }

    #[test]
    fn change_during_a_save_waits() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        assert_eq!(queue.push(2), None);
    }

    #[test]
    fn waiting_change_is_sent_when_the_save_finishes() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        queue.push(2);
        assert_eq!(queue.finished(), Some(2));
    }

    #[test]
    fn only_the_newest_waiting_change_is_sent() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        queue.push(2);
        queue.push(3);
        assert_eq!((queue.finished(), queue.finished()), (Some(3), None));
    }

    #[test]
    fn nothing_waiting_means_nothing_to_send() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        assert_eq!(queue.finished(), None);
    }

    #[test]
    fn after_an_idle_finish_the_next_change_is_sent_at_once() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        queue.finished();
        assert_eq!(queue.push(2), Some(2));
    }

    #[test]
    fn a_change_sent_from_the_queue_is_in_flight() {
        let mut queue = SaveQueue::default();
        queue.push(1);
        queue.push(2);
        queue.finished();
        assert_eq!(queue.push(3), None);
    }
}
