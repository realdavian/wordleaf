//! What is sent, and what is said when nothing comes back, against a service on this computer.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use network_access::{NetworkAccess, NoReply, Reply, ServiceAddress, ServiceKey};
use stand_in_translators::{Reaction, StandInService};

async fn post(service: &StandInService, limit: Duration) -> Result<Reply, NoReply> {
    let network = NetworkAccess::waiting_at_most(limit).unwrap();
    let address = ServiceAddress::new(&service.address()).unwrap();
    let key = ServiceKey::new("sk-1");
    network
        .post(
            &address,
            "chat/completions",
            key.as_ref(),
            b"{\"a\":1}".to_vec(),
        )
        .await
}

const LONG: Duration = Duration::from_secs(20);

#[tokio::test]
async fn the_body_and_the_key_arrive_and_the_answer_comes_back() {
    let service =
        StandInService::start(|_| Reaction::Sends(429, "Retry-After: 7", "slow down".into()))
            .unwrap();

    let reply = post(&service, LONG).await.unwrap();

    assert_eq!(
        reply,
        Reply {
            status: 429,
            wait: Some(Duration::from_secs(7)),
            body: b"slow down".to_vec()
        }
    );
    let asked = &service.asked()[0];
    assert_eq!(asked.path, "/v1/chat/completions");
    assert_eq!(asked.key.as_deref(), Some("sk-1"));
    assert_eq!(asked.body["a"], 1);
}

#[tokio::test]
async fn what_a_service_has_is_asked_for_with_the_key_and_without_a_body() {
    let service = StandInService::start(|_| Reaction::Sends(200, "", "{}".into())).unwrap();
    let network = NetworkAccess::waiting_at_most(LONG).unwrap();
    let address = ServiceAddress::new(&service.address()).unwrap();

    let reply = network
        .get(&address, "models?limit=5", ServiceKey::new("sk-1").as_ref())
        .await
        .unwrap();

    assert_eq!((reply.status, reply.body), (200, b"{}".to_vec()));
    let asked = &service.asked()[0];
    assert_eq!(asked.path, "/v1/models?limit=5");
    assert_eq!(asked.key.as_deref(), Some("sk-1"));
    assert!(asked.body.is_null());
}

#[tokio::test]
async fn neither_text_nor_key_follows_to_another_address() {
    let other = StandInService::start(|_| Reaction::Says("a".into())).unwrap();
    let to = format!("Location: {}/chat/completions", other.address());
    let to: &'static str = to.leak();
    let service = StandInService::start(move |_| Reaction::Sends(307, to, String::new())).unwrap();

    assert_eq!(post(&service, LONG).await.unwrap().status, 307);

    assert!(other.asked().is_empty());
}

#[tokio::test]
async fn each_way_of_getting_no_answer_is_told_apart() {
    let broken = StandInService::start(|_| Reaction::BreaksOff).unwrap();
    assert_eq!(post(&broken, LONG).await, Err(NoReply::BrokenOff));

    let silent = StandInService::start(|_| Reaction::IsSilent(Duration::from_secs(3))).unwrap();
    assert_eq!(
        post(&silent, Duration::from_millis(300)).await,
        Err(NoReply::TooSlow)
    );

    let network = NetworkAccess::new().unwrap();
    // A port that was free a moment ago.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    for nobody in [
        format!("http://127.0.0.1:{port}"),
        "https://nothing.invalid".into(),
    ] {
        let address = ServiceAddress::new(&nobody).unwrap();
        let reply = network.post(&address, "a", None, Vec::new()).await;
        assert_eq!(reply, Err(NoReply::NotReached), "{nobody}");
    }
}

async fn fetched(address: &str, name: &str, from: u64) -> (u16, Option<u64>, Vec<u8>, bool) {
    let network = NetworkAccess::waiting_at_most(Duration::from_millis(500)).unwrap();
    let address = ServiceAddress::new(address).unwrap();
    let mut incoming = network.fetch(&address, name, from).await.unwrap();
    let mut content = Vec::new();
    let is_whole = loop {
        match incoming.next().await {
            Ok(Some(piece)) => content.extend_from_slice(piece.as_ref()),
            Ok(None) => break true,
            Err(_) => break false,
        }
    };
    (incoming.status(), incoming.begins_at(), content, is_whole)
}

#[tokio::test]
async fn a_file_comes_in_pieces_from_any_byte_on() {
    let content = Arc::new((0..=255).cycle().take(300_000).collect::<Vec<u8>>());
    let file = content.clone();
    let service = StandInService::start(move |asked| {
        let at_most = asked.path.ends_with("breaks").then_some(1_000);
        Reaction::SendsFile(file.clone(), at_most)
    })
    .unwrap();
    let address = service.address();

    let whole = fetched(&address, "model", 0).await;
    assert_eq!(whole, (200, Some(0), content.to_vec(), true));
    let rest = fetched(&address, "model", 299_990).await;
    assert_eq!(
        rest,
        (206, Some(299_990), content[299_990..].to_vec(), true)
    );
    let none = fetched(&address, "model", 300_000).await;
    assert_eq!(none, (416, None, Vec::new(), true));
    let broken = fetched(&address, "breaks", 0).await;
    assert_eq!(broken, (200, Some(0), content[..1_000].to_vec(), false));
    assert!(service.asked().iter().all(|asked| asked.key.is_none()));
}

#[tokio::test]
async fn a_file_may_be_at_another_address_but_not_at_one_that_is_not_secure() {
    let other =
        StandInService::start(|_| Reaction::SendsFile(Arc::new(b"model".to_vec()), None)).unwrap();
    let to: &'static str = format!("Location: {}/there", other.address()).leak();
    let service = StandInService::start(move |asked| {
        let to = match asked.path.as_str() {
            "/v1/plain" => "Location: http://example.com/model",
            "/v1/circle" => "Location: /v1/circle",
            _ => to,
        };
        Reaction::Sends(302, to, String::new())
    })
    .unwrap();
    let address = service.address();

    let led_on = fetched(&address, "model", 2).await;
    assert_eq!(led_on, (206, Some(2), b"del".to_vec(), true));
    assert_eq!(other.asked()[0].path, "/v1/there");
    assert_eq!(fetched(&address, "plain", 0).await.0, 302);
    assert_eq!(fetched(&address, "circle", 0).await.0, 302);
    assert!(service.asked().len() < 10);
}

/// The place that the app's model comes from: small files are there themselves, large ones lead on to another computer.
#[tokio::test]
#[ignore = "needs the internet"]
async fn hugging_face_gives_out_files_as_expected() {
    let revision = "3e6f986e50bc409f31168973183bf653b236174d";
    let address = format!("https://huggingface.co/tencent/Hy-MT3-1.8B/resolve/{revision}");
    let network = NetworkAccess::new().unwrap();
    let address = ServiceAddress::new(&address).unwrap();
    for (name, size) in [("config.json", 1_348), ("model.safetensors", 3_582_202_056)] {
        let from = size - 100;
        let mut incoming = network.fetch(&address, name, from).await.unwrap();
        assert_eq!(incoming.begins_at(), Some(from), "{name}");
        let mut count = 0;
        while let Some(piece) = incoming.next().await.unwrap() {
            count += piece.as_ref().len();
        }
        assert_eq!(count, 100, "{name}");
    }
}
