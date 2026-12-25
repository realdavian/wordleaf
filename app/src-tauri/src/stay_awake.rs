//! Keeps the computer from falling asleep while something is translated or fetched. The screen may go dark, and closing a laptop
//! still puts it to sleep.

use std::sync::{Mutex, PoisonError};

use keepawake::{Builder, KeepAwake};

#[derive(Default)]
pub(crate) struct StayAwake(Mutex<Option<KeepAwake>>);

impl StayAwake {
    /// Asks whether there is anything to stay awake for while nobody else can change this, so that the last answer stands.
    pub(crate) fn follow(&self, is_busy: impl FnOnce() -> bool) {
        let mut awake = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match (is_busy(), awake.is_some()) {
            (true, false) => *awake = ask(),
            (false, true) => *awake = None,
            _ => {}
        }
    }
}

/// `None` when the system refuses. Then it may fall asleep, and the translation goes on when it wakes up.
fn ask() -> Option<KeepAwake> {
    Builder::default()
        .display(false)
        .idle(true)
        .sleep(false)
        .reason("Working on documents")
        .app_name("Wordleaf")
        .app_reverse_domain("io.github.realdavian.wordleaf")
        .create()
        .ok()
}
