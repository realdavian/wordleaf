//! A small model that is fetched from a server on this computer.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use model_download::{DownloadProblem, ModelFile, ModelFiles, Patience};
use network_access::{NetworkAccess, ServiceAddress};
use sha2::{Digest, Sha256};
use stand_in_translators::{Asked, Reaction, StandInService};

const QUICK: Patience = Patience {
    first_wait: Duration::from_millis(1),
    tries: 3,
};

fn description() -> Vec<u8> {
    b"{\"model\": \"small\"}".to_vec()
}

fn weights() -> Vec<u8> {
    (0..=250).cycle().take(200_000).collect()
}

fn good(asked: &Asked) -> Reaction {
    match asked.path.as_str() {
        "/v1/config.json" => Reaction::SendsFile(Arc::new(description()), None),
        "/v1/model.safetensors" => Reaction::SendsFile(Arc::new(weights()), None),
        _ => Reaction::Sends(404, "", String::new()),
    }
}

fn files_at(service: &StandInService) -> ModelFiles {
    let file = |name: &str, content: Vec<u8>| ModelFile {
        name: name.into(),
        size: content.len() as u64,
        fingerprint: Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    };
    ModelFiles {
        address: ServiceAddress::new(&service.address()).unwrap(),
        files: vec![
            file("config.json", description()),
            file("model.safetensors", weights()),
        ],
    }
}

async fn fetch(files: &ModelFiles, folder: &Path) -> Result<(), DownloadProblem> {
    let network = NetworkAccess::waiting_at_most(Duration::from_millis(500)).unwrap();
    files.fetch(&network, folder, QUICK, |_| {}).await
}

fn is_whole(folder: &Path) -> bool {
    let read = |name: &str| std::fs::read(folder.join(name)).ok();
    let names = std::fs::read_dir(folder).unwrap().count();
    read("config.json") == Some(description())
        && read("model.safetensors") == Some(weights())
        && names == 2
}

#[tokio::test]
async fn a_model_is_fetched_once_and_its_progress_only_grows() {
    let service = StandInService::start(good).unwrap();
    let files = files_at(&service);
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().join("models").join("small");
    assert!(!files.are_in(&folder));

    let noted = std::sync::Mutex::new(Vec::new());
    let network = NetworkAccess::new().unwrap();
    let note = |here| noted.lock().unwrap().push(here);
    let done = files.fetch(&network, &folder, QUICK, note).await;

    assert_eq!(done, Ok(()));
    assert!(is_whole(&folder) && files.are_in(&folder));
    let noted = noted.into_inner().unwrap();
    assert!(noted.is_sorted(), "{noted:?}");
    assert_eq!(noted.last(), Some(&files.size()));
    assert_eq!(fetch(&files, &folder).await, Ok(()));
    assert_eq!(service.asked().len(), 2, "nothing is fetched twice");

    files.remove(&folder).unwrap();
    assert_eq!(files.fetched(&folder), 0);
}

#[tokio::test]
async fn a_connection_that_breaks_off_again_and_again_costs_nothing_twice() {
    let service = StandInService::start(|asked| match good(asked) {
        Reaction::SendsFile(content, _) => Reaction::SendsFile(content, Some(30_000)),
        other => other,
    })
    .unwrap();
    let files = files_at(&service);
    let folder = tempfile::tempdir().unwrap();

    assert_eq!(fetch(&files, folder.path()).await, Ok(()));

    assert!(is_whole(folder.path()));
    let weights = service.asked().into_iter().skip(1);
    let from: Vec<_> = weights.map(|asked| asked.from.unwrap_or(0)).collect();
    // What the server had sent before it broke off may not all have arrived.
    assert!(from.is_sorted() && from.len() >= 7, "{from:?}");
}

#[tokio::test]
async fn what_was_fetched_before_a_stop_is_used() {
    let service = StandInService::start(good).unwrap();
    let files = files_at(&service);
    let folder = tempfile::tempdir().unwrap();
    let part = folder.path().join("model.safetensors.part");
    std::fs::write(&part, &weights()[..150_000]).unwrap();
    assert_eq!(files.fetched(folder.path()), 150_000);

    assert_eq!(fetch(&files, folder.path()).await, Ok(()));

    assert!(is_whole(folder.path()));
    assert_eq!(service.asked()[1].from, Some(150_000));
}

#[tokio::test]
async fn a_damaged_part_or_file_is_fetched_anew() {
    let service = StandInService::start(good).unwrap();
    let files = files_at(&service);
    let folder = tempfile::tempdir().unwrap();
    let part = folder.path().join("model.safetensors.part");
    // As long as it should be, longer, and not whole at all but with the name of the file.
    for (path, content) in [
        (&part, vec![0; 200_000]),
        (&part, vec![0; 300_000]),
        (&folder.path().join("model.safetensors"), vec![0; 10]),
    ] {
        std::fs::write(path, content).unwrap();
        assert_eq!(fetch(&files, folder.path()).await, Ok(()));
        assert!(is_whole(folder.path()));
        std::fs::remove_file(folder.path().join("model.safetensors")).unwrap();
    }
}

#[tokio::test]
async fn a_server_that_begins_anew_each_time_is_understood() {
    let service = StandInService::start(|asked| match asked.path.as_str() {
        "/v1/config.json" => Reaction::Sends(200, "", String::from_utf8(description()).unwrap()),
        _ => good(asked),
    })
    .unwrap();
    let files = files_at(&service);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("config.json.part"), "{\"mo").unwrap();

    assert_eq!(fetch(&files, folder.path()).await, Ok(()));

    assert!(is_whole(folder.path()));
}

#[tokio::test]
async fn something_else_than_the_model_never_gets_its_name() {
    let folder = tempfile::tempdir().unwrap();
    for wrong in [vec![1; 200_000], vec![1; 200_001]] {
        let wrong = Arc::new(wrong);
        let service = StandInService::start(move |asked| match asked.path.as_str() {
            "/v1/config.json" => good(asked),
            _ => Reaction::SendsFile(wrong.clone(), None),
        })
        .unwrap();
        let files = files_at(&service);

        let problem = fetch(&files, folder.path()).await.unwrap_err();

        assert_eq!(problem, DownloadProblem::NotTheModel("127.0.0.1".into()));
        assert!(!files.are_in(folder.path()));
        assert_eq!(
            files.fetched(folder.path()),
            description().len() as u64,
            "what is wrong is not kept"
        );
    }
}

#[tokio::test]
async fn a_server_in_trouble_is_asked_again_and_one_that_refuses_is_not() {
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = tries.clone();
    let service = StandInService::start(move |asked| {
        if counted.fetch_add(1, Ordering::SeqCst) < 2 {
            Reaction::Sends(503, "Retry-After: 0", String::new())
        } else {
            good(asked)
        }
    })
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(fetch(&files_at(&service), folder.path()).await, Ok(()));
    assert!(is_whole(folder.path()));

    for (status, times) in [(500, 3), (401, 1), (404, 1)] {
        let service =
            StandInService::start(move |_| Reaction::Sends(status, "", String::new())).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let problem = fetch(&files_at(&service), folder.path()).await;
        let host = "127.0.0.1".into();
        assert_eq!(problem, Err(DownloadProblem::Refused { host, status }));
        assert_eq!(service.asked().len(), times, "{status}");
    }
}

#[tokio::test]
async fn a_disk_without_room_is_told_before_anything_is_fetched() {
    let service = StandInService::start(good).unwrap();
    let mut files = files_at(&service);
    files.files[1].size = 1 << 60;
    let folder = tempfile::tempdir().unwrap();

    let problem = fetch(&files, folder.path()).await.unwrap_err();

    assert!(matches!(problem, DownloadProblem::NoRoom(_)), "{problem}");
    assert!(service.asked().is_empty());
    let sentence = DownloadProblem::NoRoom(1_250_000_000).to_string();
    assert_eq!(
        sentence,
        "The disk is too full. The model needs 1.3 GB more."
    );
}

#[tokio::test]
async fn nobody_at_the_address_is_told() {
    let service = StandInService::start(good).unwrap();
    let files = files_at(&service);
    drop(service);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let folder = tempfile::tempdir().unwrap();

    let problem = fetch(&files, folder.path()).await;

    assert_eq!(
        problem,
        Err(DownloadProblem::NotReached("127.0.0.1".into()))
    );
}
