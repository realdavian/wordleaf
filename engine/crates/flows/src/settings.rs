use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut, RangeInclusive};

use serde::{Deserialize, Serialize, Serializer};

/// One setting of a step, as it is saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    YesNo(bool),
    Number(#[serde(serialize_with = "without_needless_point")] f64),
    Text(String),
    List(Vec<SettingValue>),
    Table(BTreeMap<String, SettingValue>),
}

/// A whole number is written as `8`, not `8.0`, as the flow format has it.
fn without_needless_point<S: Serializer>(number: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    /// Every whole number up to here is exact.
    const LARGEST_EXACT: f64 = 9_007_199_254_740_992.0;
    if number.fract() == 0.0 && number.abs() <= LARGEST_EXACT {
        serializer.serialize_i64(*number as i64)
    } else {
        serializer.serialize_f64(*number)
    }
}

/// The kind of value a setting has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    Text,
    Number,
    YesNo,
    List,
    Table,
}

impl SettingKind {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "a number",
            Self::YesNo => "yes or no",
            Self::List => "a list",
            Self::Table => "a table of names and values",
        }
    }
}

impl SettingValue {
    pub fn kind(&self) -> SettingKind {
        match self {
            Self::Text(_) => SettingKind::Text,
            Self::Number(_) => SettingKind::Number,
            Self::YesNo(_) => SettingKind::YesNo,
            Self::List(_) => SettingKind::List,
            Self::Table(_) => SettingKind::Table,
        }
    }

    fn words(&self) -> String {
        match self {
            Self::Text(text) => format!("\"{text}\""),
            Self::Number(number) => number.to_string(),
            Self::YesNo(true) => "yes".into(),
            Self::YesNo(false) => "no".into(),
            Self::List(_) | Self::Table(_) => "a list of values".into(),
        }
    }
}

impl From<&str> for SettingValue {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

impl From<String> for SettingValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<f64> for SettingValue {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<i32> for SettingValue {
    fn from(number: i32) -> Self {
        Self::Number(number.into())
    }
}

impl From<bool> for SettingValue {
    fn from(yes: bool) -> Self {
        Self::YesNo(yes)
    }
}

/// The settings of one step, by name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StepSettings(BTreeMap<String, SettingValue>);

impl StepSettings {
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name) {
            Some(SettingValue::Text(text)) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        match self.0.get(name) {
            Some(SettingValue::Number(number)) => Some(*number),
            _ => None,
        }
    }

    pub fn yes_no(&self, name: &str) -> Option<bool> {
        match self.0.get(name) {
            Some(SettingValue::YesNo(yes)) => Some(*yes),
            _ => None,
        }
    }
}

impl Deref for StepSettings {
    type Target = BTreeMap<String, SettingValue>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for StepSettings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<const COUNT: usize> From<[(&str, SettingValue); COUNT]> for StepSettings {
    fn from(settings: [(&str, SettingValue); COUNT]) -> Self {
        settings
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect()
    }
}

impl FromIterator<(String, SettingValue)> for StepSettings {
    fn from_iter<I: IntoIterator<Item = (String, SettingValue)>>(settings: I) -> Self {
        Self(settings.into_iter().collect())
    }
}

/// The values a setting may have.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum AllowedValues {
    #[default]
    Any,
    OneOf(Vec<SettingValue>),
    Numbers(RangeInclusive<f64>),
}

impl AllowedValues {
    /// In words, what the value had to be. `None` when it is allowed.
    pub(crate) fn rule_broken_by(&self, value: &SettingValue) -> Option<String> {
        match (self, value) {
            (Self::OneOf(values), _) if !values.contains(value) => {
                let words: Vec<String> = values.iter().map(SettingValue::words).collect();
                Some(match words.split_last() {
                    Some((last, rest)) if !rest.is_empty() => {
                        format!("one of {} or {last}", rest.join(", "))
                    }
                    Some((last, _)) => format!("one of {last}"),
                    None => "one of nothing".into(),
                })
            }
            (Self::Numbers(range), SettingValue::Number(number)) if !range.contains(number) => {
                Some(format!("between {} and {}", range.start(), range.end()))
            }
            _ => None,
        }
    }
}

/// A setting that a type of step understands, described well enough to be shown in a form. Any other
/// setting is reported as a problem.
///
/// A saved job keeps the settings it was made with, all written out, and its saved results are reused for
/// exactly those. So two rules hold for every declared setting:
///
/// - A setting added in a later version must have a default that means "as before": saved jobs do not have it.
/// - A changed default changes new jobs only, so it must not be relied on to change saved ones.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingDeclaration {
    /// Its name in a saved flow.
    pub name: String,
    /// Its name for people.
    pub title: String,
    pub summary: String,
    pub kind: SettingKind,
    /// What the step is given when the flow says nothing.
    pub default: Option<SettingValue>,
    pub allowed: AllowedValues,
    pub is_required: bool,
    /// The setting, such as the model, may change for the rest of the work: units already finished are kept,
    /// and only the others are done with the new value. Such a setting must not change how the work divides
    /// into units, and the step's version must not depend on it.
    pub can_change_for_the_rest: bool,
}

impl SettingDeclaration {
    pub fn new(name: impl Into<String>, title: impl Into<String>, kind: SettingKind) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            summary: String::new(),
            kind,
            default: None,
            allowed: AllowedValues::Any,
            is_required: false,
            can_change_for_the_rest: false,
        }
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    pub fn default_value(mut self, value: impl Into<SettingValue>) -> Self {
        self.default = Some(value.into());
        self
    }

    pub fn allowed(mut self, allowed: AllowedValues) -> Self {
        self.allowed = allowed;
        self
    }

    pub fn required(mut self) -> Self {
        self.is_required = true;
        self
    }

    pub fn can_change_for_the_rest(mut self) -> Self {
        self.can_change_for_the_rest = true;
        self
    }
}

/// What a type of step says, in plain words, about settings it cannot work with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StepSettingsError(String);

impl StepSettingsError {
    pub fn new(problem: impl Into<String>) -> Self {
        Self(problem.into())
    }
}
