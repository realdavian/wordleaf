//! What the engine for services makes of what a service says.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use flows::{StepFailure, StopCause};
use network_access::{NetworkAccess, ServiceAddress, ServiceKey};
use stand_in_translators::{Reaction, StandInService, usual_answer};
use translation::{Answer, Ended, ITranslationEngine, Service, ServiceEngine, Tokens};

fn engine(service: &StandInService, key: Option<&str>) -> ServiceEngine {
    engine_at(&service.address(), key)
}

fn engine_at(address: &str, key: Option<&str>) -> ServiceEngine {
    ServiceEngine::new(
        NetworkAccess::waiting_at_most(Duration::from_secs(10)).unwrap(),
        Service {
            address: ServiceAddress::new(address).unwrap(),
            key: key.and_then(ServiceKey::new),
            model: "some-model".into(),
        },
    )
}

async fn ask(engine: &ServiceEngine) -> Result<Answer, StepFailure> {
    let mut answers = Vec::new();
    let mut deliver = |_, answer: Result<Answer, translation::Refused>| {
        answers.push(answer.unwrap());
        Ok(())
    };
    let result = engine
        .answer(&["Secret text".to_string()], &mut deliver)
        .await;
    match result {
        Ok(()) => Ok(answers.remove(0)),
        Err(error) => Err(error.downcast_ref::<StepFailure>().unwrap().clone()),
    }
}

/// What the engine says when the service answers like this.
async fn told(status: u16, header: &'static str, body: &str) -> StepFailure {
    let body = body.to_string();
    let service =
        StandInService::start(move |_| Reaction::Sends(status, header, body.clone())).unwrap();
    ask(&engine(&service, Some("sk-1"))).await.unwrap_err()
}

#[tokio::test]
async fn a_question_and_its_answer() {
    let service = StandInService::start(|asked| {
        // Services send empty lines while a request waits.
        Reaction::Sends(
            200,
            "",
            format!(
                "\n\n{}",
                usual_answer(&asked.prompt().to_uppercase(), "stop")
            ),
        )
    })
    .unwrap();
    let engine = engine(&service, Some("sk-1"));

    let answer = ask(&engine).await.unwrap();

    assert_eq!(answer.text, "SECRET TEXT");
    assert_eq!(answer.ended, Ended::Finished);
    assert_eq!(
        engine.used(),
        Tokens {
            sent: 100,
            received: 50
        }
    );
    assert_eq!(engine.name(), "some-model (127.0.0.1)");
    assert_eq!(engine.sends_off_the_computer(), None);
    let asked = &service.asked()[0];
    assert_eq!(asked.key.as_deref(), Some("sk-1"));
    assert_eq!(asked.body["model"], "some-model");
    assert_eq!(
        asked.body.as_object().unwrap().len(),
        3,
        "nothing that only some services know"
    );
}

#[tokio::test]
async fn trouble_with_the_whole_job_stops_it_with_its_reason() {
    use StopCause::{KeyRejected, NeedsAttention, NoCredit};
    let cases = [
        (
            401,
            r#"{"error":{"message":"Authentication Fails"}}"#,
            KeyRejected,
        ),
        (403, "", KeyRejected),
        (
            400,
            r#"[{"error":{"message":"API key not valid"}}]"#,
            KeyRejected,
        ),
        (
            402,
            r#"{"error":{"message":"Insufficient Balance"}}"#,
            NoCredit,
        ),
        (429, r#"{"error":{"code":"insufficient_quota"}}"#, NoCredit),
        (
            400,
            r#"{"error":{"message":"Your credit balance is too low"}}"#,
            NoCredit,
        ),
        (
            404,
            r#"{"error":{"message":"This is not a chat model and thus not supported in the v1/chat/completions endpoint."}}"#,
            NeedsAttention,
        ),
        (
            400,
            r#"{"error":{"message":"Model Not Exist"}}"#,
            NeedsAttention,
        ),
        (
            404,
            r#"{"error":{"message":"The model `x` does not exist"}}"#,
            NeedsAttention,
        ),
        (404, "404 page not found", NeedsAttention),
        (307, "", NeedsAttention),
        (200, "<html>Welcome</html>", NeedsAttention),
        (200, r#"{"status":"ok"}"#, NeedsAttention),
        (
            200,
            r#"{"error":{"code":402,"message":"no money"}}"#,
            NoCredit,
        ),
    ];
    for (status, body, expected) in cases {
        match told(status, "", body).await {
            StepFailure::StopJob { cause, .. } => assert_eq!(cause, expected, "{status} {body}"),
            other => panic!("{status} {body}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_busy_service_is_waited_for_as_long_as_it_says() {
    let quota = r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details"}}"#;
    for (status, header, body, expected) in [
        (429, "Retry-After: 3", "", Duration::from_secs(3)),
        (429, "retry-after-ms: 250", "", Duration::from_millis(250)),
        // Google says this of a limit for each minute, too.
        (429, "", quota, Duration::ZERO),
        (
            503,
            "Retry-After: Wed, 21 Oct 2026 07:28:00 GMT",
            "",
            Duration::ZERO,
        ),
        (529, "", "", Duration::ZERO),
        (
            200,
            "",
            &usual_answer("", "insufficient_system_resource"),
            Duration::ZERO,
        ),
    ] {
        match told(status, header, body).await {
            StepFailure::WaitAndRetry { wait, .. } => {
                assert_eq!(wait, expected, "{status} {header}")
            }
            other => panic!("{status}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_refused_text_and_an_unclear_answer_are_told_apart() {
    for (status, body) in [
        (400, r#"{"error":{"message":"Content Exists Risk"}}"#),
        (403, r#"{"error":{"message":"Your input was flagged"}}"#),
        (413, ""),
        (422, ""),
        (200, &usual_answer("", "content_filter")),
    ] {
        let told = told(status, "", body).await;
        assert!(
            matches!(told, StepFailure::SkipUnit { .. }),
            "{status} {body}: {told:?}"
        );
    }
    for (status, body) in [
        (500, ""),
        (502, "<html>"),
        (504, ""),
        (408, ""),
        (200, r#"{"error":"oh"}"#),
    ] {
        let told = told(status, "", body).await;
        assert!(
            matches!(told, StepFailure::NoClearAnswer { .. }),
            "{status} {body}: {told:?}"
        );
    }
    let service = StandInService::start(|_| Reaction::BreaksOff).unwrap();
    let told = ask(&engine(&service, None)).await.unwrap_err();
    assert!(matches!(told, StepFailure::NoClearAnswer { .. }));
}

#[tokio::test]
async fn neither_the_text_nor_the_key_is_in_what_is_told() {
    for status in [400, 401, 402, 404, 429, 500] {
        let told = told(
            status,
            "",
            r#"{"error":{"message":"bad: Secret text, sk-1"}}"#,
        )
        .await;
        let told = format!("{told:?} {told}");
        assert!(!told.contains("Secret") && !told.contains("sk-1"), "{told}");
    }
}

#[tokio::test]
async fn a_program_that_is_not_running_is_said_so() {
    // A port that was free a moment ago, with nothing behind it.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", port.local_addr().unwrap());
    drop(port);
    let engine = engine_at(&address, None);

    match ask(&engine).await.unwrap_err() {
        StepFailure::StopJob { cause, why } => {
            assert_eq!(cause, StopCause::NoConnection);
            assert!(
                why.contains("Is the program with the model running?"),
                "{why}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_service_says_which_models_it_has() {
    let service = StandInService::start(|asked| {
        assert_eq!(asked.path, "/v1/models");
        match asked.key.as_deref() {
            Some("sk-1") => {
                let list = r#"{"data": [{"id": "small"}, {"id": "embed-1"}, {"id": "large"}]}"#;
                Reaction::Sends(200, "", list.into())
            }
            _ => Reaction::Sends(401, "", r#"{"error": {"message": "no"}}"#.into()),
        }
    })
    .unwrap();

    let models = engine(&service, Some("sk-1")).listed_models().await;
    assert_eq!(models.unwrap(), ["large", "small"]);

    let refused = engine(&service, Some("sk-2")).listed_models().await;
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("refused the key"), "{why}");
    let refused = engine(&service, None).listed_models().await;
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("needs a key"), "{why}");
}

#[tokio::test]
async fn what_gives_no_list_of_models_says_so() {
    for (status, body, said) in [
        (200, "<html>Hello</html>", "is not a service for models"),
        (200, r#"{"hello": "world"}"#, "is not a service for models"),
        (404, "404 page not found", "There is no service for models"),
        (
            400,
            r#"{"error": {"message": "not here"}}"#,
            "does not say which models it has",
        ),
    ] {
        let service =
            StandInService::start(move |_| Reaction::Sends(status, "", body.into())).unwrap();
        let refused = engine(&service, None).listed_models().await.unwrap_err();
        assert!(refused.to_string().contains(said), "{refused}");
    }
}

#[test]
fn the_cost_is_told_where_the_price_is_known() {
    let service = |address, model: &str| Service {
        address: ServiceAddress::new(address).unwrap(),
        key: None,
        model: model.into(),
    };
    let tokens = Tokens {
        sent: 1_000_000,
        received: 500_000,
    };

    let cost = service("https://api.deepseek.com/v1", "deepseek-flash").cost(tokens);
    assert!(cost.is_some_and(|cost| (cost - 0.9).abs() < 1e-9));
    assert_eq!(
        service("https://api.deepseek.com", "another").cost(tokens),
        None
    );
    assert_eq!(
        service("https://api.example.com", "deepseek-flash").cost(tokens),
        None
    );
}
