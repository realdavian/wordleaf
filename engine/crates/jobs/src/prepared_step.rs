use flows::{FlowStep, IStep, StepInfo, StepSettings, StepSettingsError, StepType};

use crate::fingerprint;

/// A step of a job's flow, set up, with its settings split into those that may change for the rest of the
/// work and those that may not.
///
/// What saved results are reused for is the settings as they are written in the flow, not with the defaults
/// filled in: so a setting that a later version adds, or a default that it changes, changes nothing for a
/// saved job ([`crate::JobRunner::create_job`] writes them all out).
pub(crate) struct PreparedStep<'a> {
    pub(crate) kind: &'a StepType,
    pub(crate) step: Box<dyn IStep>,
    pub(crate) info: StepInfo,
    pub(crate) changeable: StepSettings,
    pub(crate) changeable_written: String,
    fixed_written: String,
}

impl<'a> PreparedStep<'a> {
    pub(crate) fn new(flow_step: &FlowStep, kind: &'a StepType) -> Result<Self, StepSettingsError> {
        let (changeable, fixed): (Vec<_>, Vec<_>) = flow_step
            .settings
            .iter()
            .map(|(n, v)| (n.clone(), v.clone()))
            .partition(|(name, _)| {
                kind.settings
                    .iter()
                    .any(|d| d.can_change_for_the_rest && d.name == *name)
            });
        let changeable: StepSettings = changeable.into_iter().collect();
        let written = |settings: &StepSettings| {
            fingerprint::written(settings)
                .map_err(|error| StepSettingsError::new(error.to_string()))
        };
        let step = kind.step(&flow_step.settings)?;
        Ok(Self {
            kind,
            info: step.info(),
            step,
            changeable_written: written(&changeable)?,
            changeable,
            fixed_written: written(&fixed.into_iter().collect())?,
        })
    }

    pub(crate) fn has_changeable_settings(&self) -> bool {
        self.kind.settings.iter().any(|s| s.can_change_for_the_rest)
    }

    /// See [`fingerprint::of_step`].
    pub(crate) fn fingerprint(
        &self,
        after: &str,
        previous_results: &str,
        generation: u32,
    ) -> String {
        fingerprint::of_step(
            after,
            previous_results,
            &self.kind.name,
            &self.info.version,
            &self.fixed_written,
            generation,
        )
    }
}
