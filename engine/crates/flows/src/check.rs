use std::collections::{BTreeMap, BTreeSet};

use crate::shape::reachable;
use crate::{DataKind, Flow, StepCatalog, StepSettings, StepType};

impl Flow {
    /// Everything that stops the flow from running, in plain words. Empty when it can run.
    pub fn problems(
        &self,
        catalog: &StepCatalog,
        allows_sending_off_the_computer: bool,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        if self.steps.is_empty() {
            problems.push("The flow has no steps.".to_string());
        }
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for step in &self.steps {
            *count.entry(&step.id).or_default() += 1;
        }
        for (id, _) in count.iter().filter(|(_, count)| **count > 1) {
            problems.push(format!("Two steps are both named \"{id}\"."));
        }
        // With two steps of one name, the connections cannot be told apart.
        let by_connections = !self.has_two_steps_of_one_name();
        if by_connections {
            problems.extend(self.shape_problems());
        }

        for (position, step) in self.steps.iter().enumerate() {
            let label = format!("Step {} ({})", position + 1, step.type_name);
            let Some(kind) = catalog.get(&step.type_name) else {
                problems.push(format!(
                    "Step {}: this version of the app has no step called \"{}\".",
                    position + 1,
                    step.type_name
                ));
                continue;
            };
            let given = self.given_before(position, catalog, by_connections);
            for needed in kind.takes.iter().filter(|needed| !given.contains(needed)) {
                problems.push(format!(
                    "{label} needs {needed}, which no step before it gives."
                ));
            }

            let setting_problems = setting_problems(&step.settings, kind, &label);
            // A step with a missing or wrong setting cannot be set up, so what it would send is not known.
            if !setting_problems.is_empty() {
                problems.extend(setting_problems);
                continue;
            }
            match kind.step(&step.settings) {
                Ok(step) => {
                    if let Some(sends) = step.info().sends_off_the_computer
                        && !allows_sending_off_the_computer
                    {
                        problems.push(format!(
                            "{label} would send {sends} off this computer, which isn't allowed."
                        ));
                    }
                }
                Err(error) => problems.push(format!("{label}: {error}.")),
            }
        }
        problems
    }

    /// The kinds of data there are when a step starts: the source file, and what the steps before it give.
    fn given_before(
        &self,
        position: usize,
        catalog: &StepCatalog,
        by_connections: bool,
    ) -> Vec<DataKind> {
        let before: Vec<usize> = if by_connections {
            let positions = self.positions();
            let mut back = vec![BTreeSet::new(); self.steps.len()];
            for connection in &self.connections {
                if let (Some(&from), Some(&to)) = (
                    positions.get(connection.from.as_str()),
                    positions.get(connection.to.as_str()),
                ) {
                    back[to].insert(from);
                }
            }
            reachable(position, &back).into_iter().collect()
        } else {
            (0..position).collect()
        };
        let mut given = vec![DataKind::SOURCE_FILE];
        for step in before {
            if let Some(kind) = catalog.get(&self.steps[step].type_name) {
                given.extend(kind.gives.iter().cloned());
            }
        }
        given
    }
}

fn setting_problems(settings: &StepSettings, kind: &StepType, label: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for declared in &kind.settings {
        let name = &declared.name;
        let Some(value) = settings.get(name) else {
            if declared.is_required {
                problems.push(format!("{label} is missing the setting \"{name}\"."));
            }
            continue;
        };
        if value.kind() != declared.kind {
            let words = declared.kind.words();
            problems.push(format!("{label}: the setting \"{name}\" must be {words}."));
        } else if let Some(rule) = declared.allowed.rule_broken_by(value) {
            problems.push(format!("{label}: the setting \"{name}\" must be {rule}."));
        }
    }
    for name in settings.keys() {
        if !kind.settings.iter().any(|declared| &declared.name == name) {
            problems.push(format!("{label} has no setting called \"{name}\"."));
        }
    }
    problems
}
