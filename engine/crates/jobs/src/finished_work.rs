use flows::StepSettings;

/// What made the finished units of a step that has settings which can change for the rest of the work. A
/// window asks before continuing a job, to warn that style may differ and to offer to redo everything.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedWork {
    pub step: String,
    /// The changeable settings as the flow now has them.
    pub settings_now: StepSettings,
    /// The finished units that will be kept, in the order of their first unit. Empty when something else
    /// has changed too, so that everything will be done again anyway.
    pub shares: Vec<MadeWith>,
    /// Doing them again is costly: a run does so only if its options allow it.
    pub redoing_is_costly: bool,
}

/// How many of a step's finished units one choice of settings and one maker made.
#[derive(Debug, Clone, PartialEq)]
pub struct MadeWith {
    /// The changeable settings these units were made with.
    pub settings: StepSettings,
    pub made_by: String,
    pub units: usize,
}

impl FinishedWork {
    pub fn settings_differ(&self) -> bool {
        self.shares
            .iter()
            .any(|share| share.settings != self.settings_now)
    }
}
