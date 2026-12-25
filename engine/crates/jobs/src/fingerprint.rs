//! What a step's saved results depend on. Each step's fingerprint takes in the one before it, so a change
//! redoes that step and the ones after it, and nothing before.

use std::fmt::Write;

use flows::StepSettings;
use sha2::{Digest, Sha256};

pub(crate) fn of_input(
    source_digest: &str,
    source_language: &str,
    target_language: &str,
) -> String {
    hash(&[source_digest, source_language, target_language])
}

/// `previous_results` changes when what the step before saved changes. `settings` are those that cannot
/// change for the rest of the work, as [`written`]. `generation` goes up when the work is asked to be done
/// again.
pub(crate) fn of_step(
    after: &str,
    previous_results: &str,
    type_name: &str,
    version: &str,
    settings: &str,
    generation: u32,
) -> String {
    hash(&[
        after,
        previous_results,
        type_name,
        version,
        settings,
        &generation.to_string(),
    ])
}

/// Settings in their one written form, the same for the same values: they are kept sorted by name.
pub(crate) fn written(settings: &StepSettings) -> Result<String, serde_json::Error> {
    serde_json::to_string(settings)
}

fn hash(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.as_bytes());
        // The zero byte keeps one part from running into the next.
        hash.update([0]);
    }
    hash.finalize().iter().fold(String::new(), |mut all, byte| {
        // Writing to a string cannot fail.
        let _ = write!(all, "{byte:02x}");
        all
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_same_settings_are_written_the_same_way() {
        let one = StepSettings::from([("a", 1.into()), ("b", "x".into())]);
        let other = StepSettings::from([("b", "x".into()), ("a", 1.into())]);

        assert_eq!(written(&one).unwrap(), written(&other).unwrap());
    }

    #[test]
    fn a_steps_fingerprint_changes_with_each_thing_that_can_change_a_result() {
        let all = [
            of_step("p", "r", "t", "1", "{}", 0),
            of_step("q", "r", "t", "1", "{}", 0),
            of_step("p", "s", "t", "1", "{}", 0),
            of_step("p", "r", "u", "1", "{}", 0),
            of_step("p", "r", "t", "2", "{}", 0),
            of_step("p", "r", "t", "1", r#"{"a":2}"#, 0),
            of_step("p", "r", "t", "1", "{}", 1),
            // One part does not run into the next.
            of_step("pr", "", "t", "1", "{}", 0),
        ];

        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
        assert_eq!(all[0], of_step("p", "r", "t", "1", "{}", 0));
    }

    #[test]
    fn the_inputs_fingerprint_changes_with_the_source_and_the_languages() {
        let all = [
            of_input("s", "en", "zh"),
            of_input("t", "en", "zh"),
            of_input("s", "fr", "zh"),
            of_input("s", "en", "ja"),
        ];

        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
    }
}
