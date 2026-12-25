use serde::{Deserialize, Serialize};

use crate::StepSettings;

/// One step of a saved flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowStep {
    /// Names this step within the flow. Saved results and connections point at it.
    pub id: String,
    pub settings: StepSettings,
    /// The name of a [`crate::StepType`].
    #[serde(rename = "type")]
    pub type_name: String,
}

impl FlowStep {
    pub fn new(id: impl Into<String>, type_name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            settings: StepSettings::default(),
            type_name: type_name.into(),
        }
    }

    pub fn with_settings(mut self, settings: StepSettings) -> Self {
        self.settings = settings;
        self
    }

    pub fn setting(
        mut self,
        name: impl Into<String>,
        value: impl Into<crate::SettingValue>,
    ) -> Self {
        self.settings.insert(name.into(), value.into());
        self
    }
}

/// What the step `from` gives goes on to the step `to`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Connection {
    pub from: String,
    pub to: String,
}

impl Connection {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }
}

/// A saved list of steps with their settings, and the connections between them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    /// The format has room for branches. This version runs one straight line only: see [`Flow::line`].
    /// Without them the check says which steps are not connected, which helps more than "unreadable".
    #[serde(default)]
    pub connections: Vec<Connection>,
    pub format_version: u64,
    pub name: String,
    pub steps: Vec<FlowStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlowError {
    #[error(
        "This flow was saved by a newer version of the app (flow format {0}). Update the app to use it."
    )]
    NewerVersion(u64),
    #[error("This is not a flow that can be read: it is damaged or some other kind of file.")]
    Unreadable,
}

impl Flow {
    /// The format this version of the app writes. A change that older versions could not read gets a new
    /// number, which they refuse.
    pub const CURRENT_FORMAT_VERSION: u64 = 1;

    pub fn new(
        name: impl Into<String>,
        steps: impl IntoIterator<Item = FlowStep>,
        connections: impl IntoIterator<Item = Connection>,
    ) -> Self {
        Self {
            connections: connections.into_iter().collect(),
            format_version: Self::CURRENT_FORMAT_VERSION,
            name: name.into(),
            steps: steps.into_iter().collect(),
        }
    }

    /// The steps as one straight line, in the order given.
    pub fn straight(name: impl Into<String>, steps: impl IntoIterator<Item = FlowStep>) -> Self {
        let mut flow = Self::new(name, steps, []);
        flow.connections = flow
            .steps
            .windows(2)
            .map(|pair| Connection::new(&pair[0].id, &pair[1].id))
            .collect();
        flow
    }

    pub fn decode(data: &[u8]) -> Result<Self, FlowError> {
        /// A later format may look nothing like this one; only its version number is relied on.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Version {
            format_version: u64,
        }
        let version: Version = serde_json::from_slice(data).map_err(|_| FlowError::Unreadable)?;
        if version.format_version > Self::CURRENT_FORMAT_VERSION {
            return Err(FlowError::NewerVersion(version.format_version));
        }
        serde_json::from_slice(data).map_err(|_| FlowError::Unreadable)
    }

    pub fn encode(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec_pretty(self)
    }
}
