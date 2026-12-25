//! How long to go on trying, and when to give up on a unit or a job.

use std::time::Duration;

const LONGEST_DELAY: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Times the app may stop, for whatever reason, while a unit is alone in flight, before the unit is
    /// skipped.
    pub deaths_before_skip: u32,
    /// Failures that are a unit's own after which it is skipped.
    pub failures_before_skip: u32,
    /// The same where the latest was a refusal: it costs next to nothing, and only an account that ran out of
    /// credit in between refuses a healthy unit.
    pub refusals_before_skip: u32,
    /// Different requests that fail one after another, with nothing finished in between, after which nothing more
    /// is sent before real work has gone through again. While nothing at all is finished, the job pauses there,
    /// and once when this many units have been given up.
    pub failing_units_in_a_row: usize,
    /// Answers in a row that the service is not working, after which the job pauses: with the growing delay
    /// between them, about half a minute.
    pub not_working_answers_before_pause: u32,
    /// Times in a row the step is told to wait with nothing finished. After them a finished unit is done again,
    /// and if that does not go through either, the job pauses.
    pub waits_without_progress: u32,
    pub load_reductions_before_giving_up: u32,
    /// How long the step may take to say whether what it works with is working.
    pub longest_wait_for_service_answer: Duration,
    /// Once a request has asked for the job to stop, how long the others in flight may still take: their
    /// answers may be paid for.
    pub longest_wait_for_others_at_a_stop: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            deaths_before_skip: 3,
            failures_before_skip: 4,
            refusals_before_skip: 2,
            failing_units_in_a_row: 5,
            not_working_answers_before_pause: 6,
            waits_without_progress: 30,
            load_reductions_before_giving_up: 4,
            longest_wait_for_service_answer: Duration::from_secs(30),
            longest_wait_for_others_at_a_stop: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// Doubles with each failure: 1, 2, 4 seconds and so on, up to a minute.
    pub(crate) fn delay(&self, failures: u32) -> Duration {
        let doublings = failures.max(1).saturating_sub(1).min(6);
        Duration::from_secs(1 << doublings).min(LONGEST_DELAY)
    }

    /// The waiting time a step was given, kept within reason.
    pub(crate) fn wait(&self, told: Duration) -> Duration {
        told.min(LONGEST_WAIT)
    }

    /// The most requests to have in flight once the job's load has been reduced this often: half each time.
    pub(crate) fn requests_at_once(&self, requests_at_once: usize, reductions: u32) -> usize {
        requests_at_once.checked_shr(reductions).unwrap_or(0).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_doubles_up_to_a_minute() {
        let delays: Vec<u64> = (1..=9)
            .map(|failures| RetryPolicy::default().delay(failures).as_secs())
            .collect();

        assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_given_waiting_time_is_kept_within_a_day() {
        let wait = |told| RetryPolicy::default().wait(told);

        assert_eq!(wait(Duration::ZERO), Duration::ZERO);
        assert_eq!(
            wait(Duration::from_millis(2500)),
            Duration::from_millis(2500)
        );
        assert_eq!(wait(Duration::MAX), Duration::from_secs(86_400));
    }

    #[test]
    fn each_reduction_halves_the_requests_at_once_down_to_one() {
        let policy = RetryPolicy::default();

        let numbers: Vec<usize> = (0..=4)
            .map(|reductions| policy.requests_at_once(10, reductions))
            .collect();

        assert_eq!(numbers, [10, 5, 2, 1, 1]);
        assert_eq!(policy.requests_at_once(0, 0), 1);
        assert_eq!(policy.requests_at_once(10, u32::MAX), 1);
    }
}
