//! Saved flows.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use flows::{Connection, Flow, FlowError, FlowStep, SettingValue, StepSettings};

/// The same flow as another program wrote it (sorted keys, pretty printed).
const SAVED_ELSEWHERE: &str = include_str!("fixtures/saved-flow.json");

fn translate_settings() -> StepSettings {
    StepSettings::from([
        ("model", SettingValue::from("small")),
        ("atOnce", 8.into()),
        ("share", 0.25.into()),
        ("keepTerms", true.into()),
        ("pages", SettingValue::List(vec![1.into(), 2.into()])),
        (
            "terms",
            SettingValue::Table(BTreeMap::from([("a".into(), "b".into())])),
        ),
    ])
}

fn flow() -> Flow {
    Flow::straight(
        "Translate",
        [
            FlowStep::new("read", "read pages"),
            FlowStep::new("translate", "translate").with_settings(translate_settings()),
        ],
    )
}

fn ids(flow: &Flow) -> Vec<&str> {
    flow.line()
        .unwrap()
        .into_iter()
        .map(|step| step.id.as_str())
        .collect()
}

#[test]
fn a_flow_is_the_same_after_being_written_out_and_read_back() {
    let written = flow().encode().unwrap();

    assert_eq!(Flow::decode(&written).unwrap(), flow());
    assert_eq!(flow().format_version, 1);
}

#[test]
fn a_flow_saved_elsewhere_is_read_and_written_with_the_same_values() {
    let read = Flow::decode(SAVED_ELSEWHERE.as_bytes()).unwrap();

    assert_eq!(read, flow());
    let written: serde_json::Value = serde_json::from_slice(&read.encode().unwrap()).unwrap();
    let original: serde_json::Value = serde_json::from_str(SAVED_ELSEWHERE).unwrap();
    // As values, so that `8` written back as `8.0` would count as a difference.
    assert_eq!(written, original);
}

#[test]
fn the_saved_form_of_a_flow_does_not_depend_on_the_order_of_its_settings() {
    let mut other = flow();
    let mut reversed = StepSettings::default();
    for (name, value) in translate_settings().iter().rev() {
        reversed.insert(name.clone(), value.clone());
    }
    other.steps[1].settings = reversed;

    assert_eq!(other.encode().unwrap(), flow().encode().unwrap());
}

#[test]
fn a_flow_made_from_a_list_of_steps_is_connected_as_one_line() {
    assert_eq!(flow().connections, [Connection::new("read", "translate")]);
    assert_eq!(ids(&flow()), ["read", "translate"]);
}

#[test]
fn the_saved_form_holds_the_steps_and_the_connections_between_them() {
    let saved: serde_json::Value = serde_json::from_slice(&flow().encode().unwrap()).unwrap();

    assert_eq!(
        saved["connections"],
        serde_json::json!([{"from": "read", "to": "translate"}])
    );
    assert_eq!(saved["steps"].as_array().unwrap().len(), 2);
    assert_eq!(saved["formatVersion"], 1);
}

#[test]
fn the_order_of_the_line_is_that_of_the_connections_not_of_the_list() {
    let flow = Flow::new(
        "f",
        ["c", "a", "b"].map(|id| FlowStep::new(id, "x")),
        [Connection::new("a", "b"), Connection::new("b", "c")],
    );

    assert_eq!(ids(&flow), ["a", "b", "c"]);
}

#[test]
fn a_flow_from_a_newer_version_is_refused_in_plain_words() {
    // A later format may look nothing like this one; only its version number is relied on.
    let data = br#"{"formatVersion": 2, "name": "later", "steps": {"branches": []}}"#;

    assert_eq!(Flow::decode(data), Err(FlowError::NewerVersion(2)));
    assert!(
        FlowError::NewerVersion(2)
            .to_string()
            .contains("newer version of the app")
    );
}

#[test]
fn a_file_that_is_no_flow_is_refused() {
    for text in [
        "not json",
        r#"{"name": "x", "steps": []}"#,
        r#"{"formatVersion": 1, "steps": 3}"#,
    ] {
        assert_eq!(
            Flow::decode(text.as_bytes()),
            Err(FlowError::Unreadable),
            "{text}"
        );
    }
}

#[test]
fn a_flow_without_connections_is_read_so_that_the_check_can_say_what_is_wrong() {
    let data = br#"{"formatVersion": 1, "name": "x", "steps": [{"id": "a", "type": "t", "settings": {}}]}"#;

    assert_eq!(Flow::decode(data).unwrap().connections, []);
}
