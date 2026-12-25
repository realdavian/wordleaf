//! Which units go into the next request, and in what order. Requests are made of waiting units in order.

use std::collections::{BTreeMap, VecDeque};

use storage::UnitFailures;
use tokio::time::Instant;

/// A unit that is still to be done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) key: String,
    pub(crate) size: u32,
    pub(crate) section: u32,
    /// Goes in a request by itself, because a request of several did not come through.
    pub(crate) singly: bool,
    /// What is held against it.
    pub(crate) failures: UnitFailures,
    /// It failed once while others were in flight beside it, any of which can have brought the service down.
    pub(crate) failed_beside_others: bool,
}

/// Where units wait, and where they go back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line {
    Ordinary,
    /// Units that go last, with nothing beside them: those in flight when the app stopped, and those that
    /// failed and nothing said whose fault it was.
    Suspects,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) units: Vec<Waiting>,
    pub(crate) line: Line,
    /// Set when it ran short of memory: it is tried again as it is, with nothing beside it.
    pub(crate) memory_retry: Option<MemoryRetry>,
    /// It is a finished unit, done again to see whether real work goes through.
    pub(crate) is_proof: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MemoryRetry {
    /// How many times its own settings have been made smaller.
    pub(crate) smaller_by: u32,
    /// The number of the request that ran short.
    pub(crate) first_sent: u32,
    /// What was said then.
    pub(crate) reason: String,
}

impl Request {
    pub(crate) fn proof(finished: Waiting) -> Self {
        Self {
            units: vec![finished],
            line: Line::Suspects,
            memory_retry: None,
            is_proof: true,
        }
    }

    pub(crate) fn runs_alone(&self) -> bool {
        self.memory_retry.is_some() || self.line == Line::Suspects
    }

    /// Of its units together.
    pub(crate) fn size(&self) -> u64 {
        self.units.iter().map(|unit| u64::from(unit.size)).sum()
    }

    pub(crate) fn keys(&self) -> Vec<String> {
        self.units.iter().map(|unit| unit.key.clone()).collect()
    }
}

/// How much one request may hold.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) units: usize,
    pub(crate) size: u64,
}

#[derive(Default)]
pub(crate) struct WorkQueue {
    /// Requests that ran short of memory, which go first.
    retries: VecDeque<Request>,
    ordinary: VecDeque<Waiting>,
    suspects: VecDeque<Waiting>,
    /// Out of their line until a wait is over: by when that is, then in the order they came.
    put_off: BTreeMap<(Instant, u64), (Line, Waiting)>,
    put_off_so_far: u64,
}

impl WorkQueue {
    /// Whether nothing is left, of what may go now and of what is put off.
    pub(crate) fn is_empty(&self) -> bool {
        self.retries.is_empty()
            && self.ordinary.is_empty()
            && self.suspects.is_empty()
            && self.put_off.is_empty()
    }

    pub(crate) fn next_runs_alone(&self) -> bool {
        !self.retries.is_empty() || self.ordinary.is_empty()
    }

    /// Takes the next request: a retry if there is one, else units from the front of the ordinary line, else
    /// from the suspects. It holds units of one section only, and no more than the limits allow. A unit larger
    /// than the size limit goes by itself.
    pub(crate) fn next(&mut self, limits: Limits) -> Option<Request> {
        if let Some(retry) = self.retries.pop_front() {
            return Some(retry);
        }
        let (waiting, line) = if self.ordinary.is_empty() {
            (&mut self.suspects, Line::Suspects)
        } else {
            (&mut self.ordinary, Line::Ordinary)
        };
        let first = waiting.pop_front()?;
        let (alone, section) = (first.singly, first.section);
        let mut size = u64::from(first.size);
        let mut units = vec![first];
        while !alone
            && units.len() < limits.units
            && let Some(next) = waiting.pop_front_if(|next| {
                !next.singly
                    && next.section == section
                    && size.saturating_add(u64::from(next.size)) <= limits.size
            })
        {
            size += u64::from(next.size);
            units.push(next);
        }
        Some(Request {
            units,
            line,
            memory_retry: None,
            is_proof: false,
        })
    }

    pub(crate) fn add(&mut self, unit: Waiting, line: Line) {
        self.line(line).push_back(unit);
    }

    /// Back to the front of their line, in the order given.
    pub(crate) fn put_first(&mut self, units: Vec<Waiting>, line: Line) {
        let waiting = self.line(line);
        for unit in units.into_iter().rev() {
            waiting.push_front(unit);
        }
    }

    /// Keeps units out of their line until `until`.
    pub(crate) fn put_off(&mut self, units: Vec<Waiting>, until: Instant, line: Line) {
        for unit in units {
            self.put_off
                .insert((until, self.put_off_so_far), (line, unit));
            self.put_off_so_far += 1;
        }
    }

    /// Puts the units whose wait is over at the front of their lines, so that the end of a step is not made
    /// of those that failed once.
    pub(crate) fn end_waits(&mut self, now: Instant) {
        let mut over = Vec::new();
        while let Some(first) = self.put_off.first_entry()
            && first.key().0 <= now
        {
            over.push(first.remove());
        }
        // The last of them first, so that they keep their order.
        for (line, unit) in over.into_iter().rev() {
            self.line(line).push_front(unit);
        }
    }

    /// When the next of the waits is over.
    pub(crate) fn next_wait_over(&self) -> Option<Instant> {
        self.put_off.keys().next().map(|(until, _)| *until)
    }

    /// Keeps a request whole, to be tried by itself before anything else.
    pub(crate) fn retry(&mut self, request: Request) {
        self.retries.push_back(request);
    }

    fn line(&mut self, line: Line) -> &mut VecDeque<Waiting> {
        match line {
            Line::Ordinary => &mut self.ordinary,
            Line::Suspects => &mut self.suspects,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn unit(key: &str, size: u32, section: u32) -> Waiting {
        Waiting {
            key: key.into(),
            size,
            section,
            ..Waiting::default()
        }
    }

    fn queue(units: impl IntoIterator<Item = Waiting>) -> WorkQueue {
        let mut queue = WorkQueue::default();
        for unit in units {
            queue.add(unit, Line::Ordinary);
        }
        queue
    }

    /// The keys of each request, one string for each.
    fn requests(queue: &mut WorkQueue, units: usize, size: u64) -> Vec<String> {
        std::iter::from_fn(|| queue.next(Limits { units, size }))
            .map(|request| request.keys().concat())
            .collect()
    }

    #[test]
    fn a_request_holds_no_more_units_than_the_step_takes() {
        let mut queue = queue(["a", "b", "c", "d", "e"].map(|key| unit(key, 0, 0)));

        assert_eq!(requests(&mut queue, 2, u64::MAX), ["ab", "cd", "e"]);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_request_stays_inside_the_size_and_a_larger_unit_goes_by_itself() {
        let sizes = [3, 3, 3, 10, 0, 1, 6];
        let units = ["a", "b", "c", "d", "e", "f", "g"].into_iter().zip(sizes);
        let mut queue = queue(units.map(|(key, size)| unit(key, size, 0)));

        assert_eq!(requests(&mut queue, 9, 6), ["ab", "c", "d", "ef", "g"]);
    }

    #[test]
    fn a_request_never_reaches_into_another_section() {
        let sections = [0, 0, 1, 1, 1, 0];
        let units = ["a", "b", "c", "d", "e", "f"].into_iter().zip(sections);
        let mut queue = queue(units.map(|(key, section)| unit(key, 0, section)));

        assert_eq!(requests(&mut queue, 9, u64::MAX), ["ab", "cde", "f"]);
    }

    #[test]
    fn a_unit_that_goes_singly_shares_a_request_with_none() {
        let mut units = ["a", "b", "c", "d"].map(|key| unit(key, 0, 0));
        units[1].singly = true;
        let mut queue = queue(units);

        assert_eq!(requests(&mut queue, 9, u64::MAX), ["a", "b", "cd"]);
    }

    #[test]
    fn retries_go_first_and_suspects_last_and_both_run_alone() {
        let mut queue = WorkQueue::default();
        queue.add(unit("s", 0, 0), Line::Suspects);
        queue.add(unit("a", 0, 0), Line::Ordinary);
        let retry = Request {
            units: vec![unit("r", 0, 0), unit("q", 0, 0)],
            line: Line::Ordinary,
            memory_retry: Some(MemoryRetry {
                smaller_by: 0,
                first_sent: 0,
                reason: String::new(),
            }),
            is_proof: false,
        };
        queue.retry(retry);
        let limits = Limits { units: 9, size: 0 };

        let mut order = Vec::new();
        while !queue.is_empty() {
            let alone = queue.next_runs_alone();
            let request = queue.next(limits).unwrap();
            assert_eq!(alone, request.runs_alone());
            order.push((request.keys().concat(), alone));
        }

        assert_eq!(
            order,
            [("rq".into(), true), ("a".into(), false), ("s".into(), true)]
        );
    }

    #[test]
    fn a_unit_that_is_put_off_comes_back_when_its_wait_is_over() {
        let (now, second) = (Instant::now(), Duration::from_secs(1));
        let mut queue = queue([unit("c", 0, 0)]);
        queue.put_off(vec![unit("b", 0, 0)], now + 2 * second, Line::Ordinary);
        let both = vec![unit("a", 0, 0), unit("d", 0, 0)];
        queue.put_off(both, now + second, Line::Ordinary);
        assert_eq!(queue.next_wait_over(), Some(now + second));

        queue.end_waits(now);
        assert_eq!(requests(&mut queue, 1, 0), ["c"]);
        assert!(!queue.is_empty());
        queue.add(unit("e", 0, 0), Line::Ordinary);
        queue.end_waits(now + 2 * second);

        // Ahead of what was waiting all along.
        assert_eq!(requests(&mut queue, 1, 0), ["a", "d", "b", "e"]);
        assert!(queue.is_empty() && queue.next_wait_over().is_none());
    }

    #[test]
    fn units_put_back_keep_their_order() {
        let mut queue = queue([unit("c", 0, 0)]);
        queue.put_first(vec![unit("a", 0, 0), unit("b", 0, 0)], Line::Ordinary);

        assert_eq!(requests(&mut queue, 1, 0), ["a", "b", "c"]);
    }
}
