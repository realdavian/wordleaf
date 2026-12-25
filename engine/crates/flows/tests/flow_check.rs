//! The check of a flow.
// This file holds only tests, so its helpers may unwrap as the tests do.
#![allow(clippy::unwrap_used)]

use flows::{
    AllowedValues, Connection, DataKind, Flow, FlowStep, IStep, SettingDeclaration, SettingKind,
    SettingValue, StepCatalog, StepFuture, StepInfo, StepInput, StepResults, StepSettings,
    StepSettingsError, StepType, Unit,
};

/// A step that only declares itself: the check never runs it.
struct DeclaredStep(StepInfo);

impl IStep for DeclaredStep {
    fn info(&self) -> StepInfo {
        self.0.clone()
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        _: &'a [String],
        _: &'a StepInput,
        _: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn kind(
    name: &'static str,
    takes: &[DataKind],
    gives: &[DataKind],
    settings: Vec<SettingDeclaration>,
    sends: Option<&'static str>,
) -> StepType {
    let summary = format!("Does {name}.");
    let mut title = name.to_string();
    title[..1].make_ascii_uppercase();
    StepType::new(name, title, summary, move |settings: &StepSettings| {
        if settings.number("atOnce") == Some(3.0) {
            return Err(StepSettingsError::new("atOnce cannot be three"));
        }
        let info = StepInfo {
            version: "1".into(),
            sends_off_the_computer: sends.map(String::from),
            ..StepInfo::default()
        };
        Ok(Box::new(DeclaredStep(info)) as Box<dyn IStep>)
    })
    .takes(takes.iter().cloned())
    .gives(gives.iter().cloned())
    .settings(settings)
}

fn catalog() -> StepCatalog {
    let pages = DataKind::PAGES_WITH_TEXT;
    let translated = DataKind::TRANSLATED_TEXT;
    StepCatalog::new([
        kind(
            "read",
            &[DataKind::SOURCE_FILE],
            std::slice::from_ref(&pages),
            vec![],
            None,
        ),
        kind(
            "translate",
            std::slice::from_ref(&pages),
            std::slice::from_ref(&translated),
            vec![
                SettingDeclaration::new("model", "Model", SettingKind::Text).required(),
                SettingDeclaration::new("atOnce", "At once", SettingKind::Number)
                    .default_value(8)
                    .allowed(AllowedValues::Numbers(1.0..=64.0)),
                SettingDeclaration::new("tone", "Tone", SettingKind::Text)
                    .default_value("plain")
                    .allowed(AllowedValues::OneOf(vec!["plain".into(), "formal".into()])),
            ],
            None,
        ),
        kind(
            "translate online",
            std::slice::from_ref(&pages),
            std::slice::from_ref(&translated),
            vec![],
            Some("the text of every paragraph"),
        ),
        kind(
            "lay out",
            &[pages, translated],
            &[DataKind::LAID_OUT_PAGES],
            vec![],
            None,
        ),
    ])
    .unwrap()
}

fn problems(steps: impl IntoIterator<Item = FlowStep>) -> Vec<String> {
    Flow::straight("f", steps).problems(&catalog(), false)
}

fn shape_problems(ids: &[&str], connections: &[(&str, &str)]) -> Vec<String> {
    Flow::new(
        "f",
        ids.iter().map(|id| FlowStep::new(*id, "read")),
        connections
            .iter()
            .map(|(from, to)| Connection::new(*from, *to)),
    )
    .problems(&catalog(), false)
}

fn read() -> FlowStep {
    FlowStep::new("1", "read")
}

fn translate() -> FlowStep {
    FlowStep::new("2", "translate").setting("model", "small")
}

const ONLY_A_LINE: &str = "For now a flow has to be one straight line of steps.";

#[test]
fn a_flow_whose_steps_fit_has_no_problems() {
    assert_eq!(
        problems([read(), translate(), FlowStep::new("3", "lay out")]),
        [""; 0]
    );
}

#[test]
fn every_problem_is_given_and_not_only_the_first() {
    let found = problems([
        FlowStep::new("a", "lay out"),
        FlowStep::new("b", "sparkle"),
        FlowStep::new("c", "translate")
            .setting("atOnce", "many")
            .setting("speed", 2),
        FlowStep::new("c", "translate online"),
    ]);

    assert_eq!(
        found,
        [
            "Two steps are both named \"c\".",
            "Step 1 (lay out) needs pages with text, which no step before it gives.",
            "Step 1 (lay out) needs translated text, which no step before it gives.",
            "Step 2: this version of the app has no step called \"sparkle\".",
            "Step 3 (translate) needs pages with text, which no step before it gives.",
            "Step 3 (translate) is missing the setting \"model\".",
            "Step 3 (translate): the setting \"atOnce\" must be a number.",
            "Step 3 (translate) has no setting called \"speed\".",
            "Step 4 (translate online) needs pages with text, which no step before it gives.",
            "Step 4 (translate online) would send the text of every paragraph off this computer, which isn't allowed.",
        ]
    );
}

#[test]
fn sending_off_the_computer_is_no_problem_when_allowed() {
    let steps = [read(), FlowStep::new("2", "translate online")];
    let flow = Flow::straight("f", steps);

    assert_eq!(flow.problems(&catalog(), true), [""; 0]);
    assert_eq!(flow.problems(&catalog(), false).len(), 1);
}

#[test]
fn a_step_that_refuses_its_settings_is_reported_in_its_own_words() {
    let steps = [read(), translate().setting("atOnce", 3)];

    assert_eq!(
        problems(steps),
        ["Step 2 (translate): atOnce cannot be three."]
    );
}

#[test]
fn a_setting_outside_what_is_allowed_is_reported() {
    let steps = [
        read(),
        translate().setting("atOnce", 65).setting("tone", "loud"),
    ];

    assert_eq!(
        problems(steps),
        [
            "Step 2 (translate): the setting \"atOnce\" must be between 1 and 64.",
            "Step 2 (translate): the setting \"tone\" must be one of \"plain\" or \"formal\".",
        ]
    );
}

#[test]
fn a_step_is_set_up_with_the_defaults_of_what_was_not_set() {
    let catalog = catalog();
    let completed = catalog
        .get("translate")
        .unwrap()
        .completed(&translate().setting("atOnce", 2).settings);

    assert_eq!(
        completed,
        StepSettings::from([
            ("model", SettingValue::from("small")),
            ("atOnce", 2.into()),
            ("tone", "plain".into())
        ])
    );
}

#[test]
fn a_step_describes_itself_well_enough_to_be_drawn() {
    let catalog = catalog();
    let translate = catalog.get("translate").unwrap();

    assert_eq!(translate.title, "Translate");
    assert_eq!(translate.summary, "Does translate.");
    assert_eq!(translate.takes, [DataKind::PAGES_WITH_TEXT]);
    assert_eq!(translate.gives, [DataKind::TRANSLATED_TEXT]);
    let at_once = translate
        .settings
        .iter()
        .find(|setting| setting.name == "atOnce")
        .unwrap();
    assert_eq!(at_once.title, "At once");
    assert_eq!(at_once.kind, SettingKind::Number);
    assert_eq!(at_once.default, Some(8.into()));
    assert_eq!(at_once.allowed, AllowedValues::Numbers(1.0..=64.0));
    let names: Vec<_> = catalog.all().map(|kind| kind.name.as_str()).collect();
    assert_eq!(names, ["lay out", "read", "translate", "translate online"]);
}

#[test]
fn two_types_of_step_cannot_have_one_name() {
    let twice = StepCatalog::new([
        kind("read", &[], &[], vec![], None),
        kind("read", &[], &[], vec![], None),
    ]);

    assert_eq!(
        twice.err().unwrap().to_string(),
        "Two types of step are both named \"read\"."
    );
}

#[test]
fn a_branch_is_refused_in_plain_words() {
    assert_eq!(
        shape_problems(&["a", "b", "c"], &[("a", "b"), ("a", "c")]),
        ["The flow branches after step 1 (read).", ONLY_A_LINE]
    );
}

#[test]
fn branches_that_meet_again_are_refused() {
    assert_eq!(
        shape_problems(
            &["a", "b", "c", "d"],
            &[("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")]
        ),
        [
            "The flow branches after step 1 (read).",
            "More than one step leads into step 4 (read).",
            ONLY_A_LINE
        ]
    );
}

#[test]
fn a_loop_is_refused() {
    assert_eq!(
        shape_problems(&["a", "b", "c"], &[("a", "b"), ("b", "c"), ("c", "b")]),
        [
            "More than one step leads into step 2 (read).",
            "The flow goes round in a loop through step 2 (read).",
            ONLY_A_LINE
        ]
    );
    assert_eq!(
        shape_problems(&["a", "b"], &[("a", "b"), ("b", "a")]),
        [
            "The flow goes round in a loop through step 1 (read).",
            ONLY_A_LINE
        ]
    );
    assert_eq!(
        shape_problems(&["a"], &[("a", "a")]),
        [
            "The flow goes round in a loop through step 1 (read).",
            ONLY_A_LINE
        ]
    );
}

#[test]
fn a_step_that_is_not_connected_is_refused() {
    assert_eq!(
        shape_problems(&["a", "b", "c"], &[("a", "b")]),
        [
            "Step 3 (read) is not connected to any other step.",
            "The flow has more than one start: step 1 (read) and step 3 (read).",
            ONLY_A_LINE
        ]
    );
}

#[test]
fn two_starts_are_refused() {
    assert_eq!(
        shape_problems(&["a", "b", "c", "d"], &[("a", "b"), ("c", "d")]),
        [
            "The flow has more than one start: step 1 (read) and step 3 (read).",
            ONLY_A_LINE
        ]
    );
}

#[test]
fn a_connection_to_a_step_that_is_not_there_is_refused() {
    assert_eq!(
        shape_problems(&["a"], &[("a", "z")]),
        [
            "A connection points at a step called \"z\", which the flow doesn't have.",
            ONLY_A_LINE
        ]
    );
}

#[test]
fn the_shape_and_the_settings_are_reported_together() {
    let flow = Flow::new(
        "f",
        [
            FlowStep::new("a", "translate"),
            FlowStep::new("b", "sparkle"),
        ],
        [],
    );

    let found = flow.problems(&catalog(), false);

    assert!(found.contains(&"Step 1 (translate) is missing the setting \"model\".".to_string()));
    assert!(
        found.contains(
            &"Step 2: this version of the app has no step called \"sparkle\".".to_string()
        )
    );
    assert!(found.contains(&ONLY_A_LINE.to_string()));
}

#[test]
fn a_flow_with_no_steps_is_a_problem() {
    assert_eq!(problems([]), ["The flow has no steps."]);
}

#[test]
fn a_kind_that_is_not_named_in_the_base_can_be_given_and_taken() {
    let glossary = DataKind::new("glossary");
    let catalog = StepCatalog::new([
        kind(
            "find terms",
            &[DataKind::SOURCE_FILE],
            std::slice::from_ref(&glossary),
            vec![],
            None,
        ),
        kind(
            "use terms",
            std::slice::from_ref(&glossary),
            &[],
            vec![],
            None,
        ),
    ])
    .unwrap();
    let flow = Flow::straight(
        "f",
        [
            FlowStep::new("1", "find terms"),
            FlowStep::new("2", "use terms"),
        ],
    );

    assert_eq!(flow.problems(&catalog, false), [""; 0]);
}
