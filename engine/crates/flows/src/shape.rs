use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{Flow, FlowStep};

impl Flow {
    /// The steps in the order of their connections, or `None` when they are not one straight line.
    pub fn line(&self) -> Option<Vec<&FlowStep>> {
        if self.has_two_steps_of_one_name() || !self.shape_problems().is_empty() {
            return None;
        }
        let by_id: HashMap<&str, &FlowStep> = self
            .steps
            .iter()
            .map(|step| (step.id.as_str(), step))
            .collect();
        let next: HashMap<&str, &str> = self
            .connections
            .iter()
            .map(|c| (c.from.as_str(), c.to.as_str()))
            .collect();
        let targets: HashSet<&str> = next.values().copied().collect();
        let first = self
            .steps
            .iter()
            .find(|step| !targets.contains(step.id.as_str()));
        Some(
            std::iter::successors(first, |step| {
                next.get(step.id.as_str())
                    .and_then(|id| by_id.get(id).copied())
            })
            .collect(),
        )
    }

    pub(crate) fn has_two_steps_of_one_name(&self) -> bool {
        self.steps
            .iter()
            .map(|step| &step.id)
            .collect::<HashSet<_>>()
            .len()
            != self.steps.len()
    }

    /// The positions of the steps, by id.
    pub(crate) fn positions(&self) -> HashMap<&str, usize> {
        self.steps
            .iter()
            .enumerate()
            .map(|(position, step)| (step.id.as_str(), position))
            .collect()
    }

    /// What keeps the flow from being one straight line. Step ids must differ.
    pub(crate) fn shape_problems(&self) -> Vec<String> {
        let positions = self.positions();
        let name =
            |position: usize| format!("step {} ({})", position + 1, self.steps[position].type_name);

        let mut problems = Vec::new();
        let mut outgoing = vec![BTreeSet::new(); self.steps.len()];
        let mut incoming = outgoing.clone();
        for connection in self.connections.iter().collect::<BTreeSet<_>>() {
            let ends = (
                positions.get(connection.from.as_str()),
                positions.get(connection.to.as_str()),
            );
            let (Some(&from), Some(&to)) = ends else {
                let missing = if ends.0.is_none() {
                    &connection.from
                } else {
                    &connection.to
                };
                problems.push(format!(
                    "A connection points at a step called \"{missing}\", which the flow doesn't have."
                ));
                continue;
            };
            outgoing[from].insert(to);
            incoming[to].insert(from);
        }

        let steps = 0..self.steps.len();
        for step in steps.clone().filter(|&step| outgoing[step].len() > 1) {
            problems.push(format!("The flow branches after {}.", name(step)));
        }
        for step in steps.clone().filter(|&step| incoming[step].len() > 1) {
            problems.push(format!("More than one step leads into {}.", name(step)));
        }
        if let Some(looped) = steps
            .clone()
            .find(|&step| reachable(step, &outgoing).contains(&step))
        {
            problems.push(format!(
                "The flow goes round in a loop through {}.",
                name(looped)
            ));
        }
        if self.steps.len() > 1 {
            for step in steps
                .clone()
                .filter(|&s| outgoing[s].is_empty() && incoming[s].is_empty())
            {
                problems.push(format!(
                    "Step {} ({}) is not connected to any other step.",
                    step + 1,
                    self.steps[step].type_name
                ));
            }
        }
        let starts: Vec<String> = steps
            .filter(|&s| incoming[s].is_empty())
            .map(name)
            .collect();
        if starts.len() > 1 {
            problems.push(format!(
                "The flow has more than one start: {}.",
                starts.join(" and ")
            ));
        }
        if !problems.is_empty() {
            problems.push("For now a flow has to be one straight line of steps.".into());
        }
        problems
    }
}

/// Every step that can be got to from `start` by following the connections. `start` is in it only if the
/// connections lead back to it.
pub(crate) fn reachable(start: usize, next: &[BTreeSet<usize>]) -> HashSet<usize> {
    let mut found = HashSet::new();
    let mut waiting: Vec<usize> = next[start].iter().copied().collect();
    while let Some(step) = waiting.pop() {
        if found.insert(step) {
            waiting.extend(&next[step]);
        }
    }
    found
}
