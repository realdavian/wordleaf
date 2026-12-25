//! Keeps a panic inside a step from ending the run, so that it counts against the unit like any other
//! error that was not foreseen.

use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;

/// The panic's message is dropped here: it may hold text of the document.
pub(crate) struct Panicked;

pub(crate) async fn catching_panic<F: Future>(future: F) -> Result<F::Output, Panicked> {
    let mut future = pin!(future);
    // The future is never polled again after it panicked, and what it shares with the runner is behind
    // locks that are recovered when poisoned.
    poll_fn(
        move |context| match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(Err(Panicked)),
        },
    )
    .await
}
