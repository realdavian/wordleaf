//! How many requests run side by side, and when the next one may start.

use std::time::Duration;

use tokio::time::Instant;

/// Two waits that end within this of each other are one wait, and are said once.
const THE_SAME_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct Pace {
    /// The step's own number of requests at once.
    most: usize,
    /// Lowered when told to wait, and raised again as requests succeed.
    allowed: usize,
    /// Successful requests since `allowed` last changed.
    successes: usize,
    /// The number of the first request sent after the last halving.
    halved_at: u32,
    /// No new request starts before this.
    held_until: Option<Instant>,
}

impl Pace {
    pub(crate) fn new(most: usize) -> Self {
        let most = most.max(1);
        Self {
            most,
            allowed: most,
            successes: 0,
            halved_at: 0,
            held_until: None,
        }
    }

    /// The most requests to have in flight, where `reduced` is what memory allows.
    pub(crate) fn at_once(&self, reduced: usize) -> usize {
        self.allowed.min(reduced).max(1)
    }

    /// A request was refused for coming too soon. The number in force is halved, unless the request was sent
    /// before the last halving, which was for the same wave. `next` is the number the next request gets.
    /// Returns whether it was halved.
    pub(crate) fn told_to_wait(&mut self, request: u32, next: u32, at_once: usize) -> bool {
        self.successes = 0;
        if request < self.halved_at {
            return false;
        }
        self.allowed = (at_once / 2).max(1);
        self.halved_at = next;
        true
    }

    /// After as many successful requests as are allowed now, one more is allowed. Only those sent since the
    /// last halving show that the new number is taken.
    pub(crate) fn succeeded(&mut self, request: u32) {
        if request < self.halved_at || self.allowed >= self.most {
            return;
        }
        self.successes += 1;
        if self.successes >= self.allowed {
            self.allowed += 1;
            self.successes = 0;
        }
    }

    /// Holds back new requests for this long. Returns whether that is news: more than what already held.
    pub(crate) fn hold(&mut self, wait: Duration) -> bool {
        let now = Instant::now();
        let until = now + wait;
        let held = self.held_until(now);
        if held.is_none_or(|held| until > held) {
            self.held_until = Some(until);
        }
        !wait.is_zero() && held.is_none_or(|held| until > held + THE_SAME_WAIT)
    }

    /// When new requests may start, if they may not yet at `now`. The caller reads the clock, so that all
    /// it decides at one time agrees.
    pub(crate) fn held_until(&self, now: Instant) -> Option<Instant> {
        self.held_until.filter(|until| *until > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wave_of_refusals_halves_the_number_once() {
        let mut pace = Pace::new(8);

        // Requests 0 to 7 are in flight; three of them are refused.
        let halved: Vec<bool> = (0..3)
            .map(|request| pace.told_to_wait(request, 8, pace.at_once(8)))
            .collect();

        assert_eq!(halved, [true, false, false]);
        assert_eq!(pace.at_once(8), 4);
        // Request 8 was sent after the halving: its refusal is news.
        assert!(pace.told_to_wait(8, 9, 4));
        assert_eq!(pace.at_once(8), 2);
    }

    #[test]
    fn it_never_goes_below_one_nor_above_the_steps_own_number() {
        let mut pace = Pace::new(2);
        for request in 0..3 {
            pace.told_to_wait(request, request + 1, pace.at_once(2));
        }
        assert_eq!(pace.at_once(2), 1);

        for request in 3..20 {
            pace.succeeded(request);
        }

        assert_eq!(pace.at_once(9), 2);
    }

    #[test]
    fn it_grows_by_one_after_as_many_successes_as_are_allowed_now() {
        let mut pace = Pace::new(8);
        pace.told_to_wait(0, 8, 8);

        // Sent before the halving: they show nothing about the new number.
        for request in 1..8 {
            pace.succeeded(request);
        }
        assert_eq!(pace.at_once(8), 4);

        let grown: Vec<usize> = (8..19)
            .map(|request| {
                pace.succeeded(request);
                pace.at_once(8)
            })
            .collect();

        assert_eq!(grown, [4, 4, 4, 5, 5, 5, 5, 5, 6, 6, 6]);
    }

    #[test]
    fn memory_can_allow_less_than_the_provider_does() {
        let pace = Pace::new(8);

        assert_eq!(pace.at_once(2), 2);
        assert_eq!(pace.at_once(0), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_lasts_as_long_as_the_longest_asked_and_is_said_once() {
        let mut pace = Pace::new(4);
        assert_eq!(pace.held_until(Instant::now()), None);
        assert!(!pace.hold(Duration::ZERO));

        assert!(pace.hold(Duration::from_secs(30)));
        assert!(!pace.hold(Duration::from_millis(30_500)));
        assert!(!pace.hold(Duration::from_secs(5)));
        assert!(pace.hold(Duration::from_secs(60)));

        assert_eq!(
            pace.held_until(Instant::now()),
            Some(Instant::now() + Duration::from_secs(60))
        );
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(pace.held_until(Instant::now()), None);
        assert!(pace.hold(Duration::from_secs(1)));
    }
}
