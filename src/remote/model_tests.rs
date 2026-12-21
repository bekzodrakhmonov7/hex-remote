//! Seam 1, Server model management: a device lists a real `hex serve`'s
//! Models and changes the Server-wide model, following its download. The
//! server's catalog is a fake that downloads nothing and its engine a fake
//! that loads nothing.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::TempDir;
use super::client::{Connection, Credentials, Refused, ServerState};
use super::dictation_tests::{
    device_engine, files_in, no_local_model, one_second, pair, serve, serve_with,
};
use super::protocol::{PROTOCOL_VERSION, ServerModel, ServerModels, Stage};
use super::server_models::{Catalog, Progress};
use crate::transcription::models::{
    ModelPreparationStage, TranscriptionModelId, TranscriptionSelection,
};

const WHISPER: &str = "whisper_large_v3_turbo";
const WHISPER_BYTES: u64 = 1_600;

/// Offers Parakeet v3 (on the server already) and Whisper turbo (not yet).
/// A download reports a quarter done, then waits for the test when gated.
#[derive(Default)]
pub(super) struct FakeCatalog {
    gate: Mutex<Option<Receiver<Result<(), String>>>>,
    pub(super) prepared: Mutex<Vec<TranscriptionSelection>>,
    pub(super) chosen: Mutex<Vec<TranscriptionSelection>>,
}

impl FakeCatalog {
    /// A catalog whose downloads finish as the returned sender says.
    fn gated() -> (Arc<Self>, Sender<Result<(), String>>) {
        let (release, gate) = channel();
        let catalog = Self {
            gate: Mutex::new(Some(gate)),
            ..Self::default()
        };
        (Arc::new(catalog), release)
    }
}

impl Catalog for FakeCatalog {
    fn models(&self, _: &str) -> Vec<ServerModel> {
        vec![
            ServerModel {
                id: "parakeet_v3".into(),
                name: "Parakeet v3".into(),
                bytes: Some(600),
                installed: true,
            },
            ServerModel {
                id: WHISPER.into(),
                name: "Whisper turbo".into(),
                bytes: Some(WHISPER_BYTES),
                installed: false,
            },
        ]
    }

    fn prepare(
        &self,
        selection: &TranscriptionSelection,
        progress: &Progress,
    ) -> Result<(), String> {
        self.prepared.lock().unwrap().push(selection.clone());
        ModelPreparationStage::Downloading.store(&progress.stage);
        progress
            .downloaded
            .store(WHISPER_BYTES / 4, Ordering::Relaxed);
        let gate = self.gate.lock().unwrap();
        let result = gate
            .as_ref()
            .map_or(Ok(()), |gate| gate.recv().unwrap_or(Ok(())));
        progress.downloaded.store(WHISPER_BYTES, Ordering::Relaxed);
        result
    }

    fn chosen(&self, selection: &TranscriptionSelection) {
        self.chosen.lock().unwrap().push(selection.clone());
    }
}

fn connection(paired: super::client::Paired) -> Connection {
    Connection::new(paired.server, paired.credentials, PROTOCOL_VERSION)
}

/// Asks for the list until `done` holds, as a device's picker does.
fn until(connection: &Connection, done: impl Fn(&ServerModels) -> bool) -> ServerModels {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let models = connection.models().unwrap();
        if done(&models) {
            return models;
        }
        assert!(
            Instant::now() < deadline,
            "the server never got there: {models:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_device_lists_the_servers_models_with_its_name_and_paired_devices() {
    let dir = TempDir::new("models-list");
    let (server, _) = serve(&dir);
    let models = connection(pair(&server)).models().unwrap();
    assert_eq!(models.name, "Studio");
    assert_eq!(models.devices, 1);
    assert_eq!(models.selected.as_deref(), Some("parakeet_v3"));
    assert_eq!(models.language, "en");
    assert_eq!(
        models
            .models
            .iter()
            .map(|model| (model.id.as_str(), model.installed))
            .collect::<Vec<_>>(),
        [("parakeet_v3", true), (WHISPER, false)]
    );
    assert_eq!(models.preparing, None);
}

#[test]
fn every_paired_device_counts_toward_the_server_wide_model() {
    let dir = TempDir::new("models-devices");
    let first = {
        let (server, _) = serve(&dir);
        pair(&server)
    };
    // A restart opens a new code for the second device.
    let (server, _) = serve_with(
        &dir,
        "127.0.0.1:0".parse().unwrap(),
        Arc::new(FakeCatalog::default()),
    );
    pair(&server);
    let moved = crate::app_settings::RemoteServer {
        address: server.address().to_string(),
        ..first.server
    };
    let models = Connection::new(moved, first.credentials, PROTOCOL_VERSION)
        .models()
        .unwrap();
    assert_eq!(models.devices, 2);
}

#[test]
fn choosing_a_model_downloads_it_on_the_server_with_progress_then_switches() {
    let dir = TempDir::new("models-choose");
    let (catalog, release) = FakeCatalog::gated();
    let (server, _) = serve_with(&dir, "127.0.0.1:0".parse().unwrap(), catalog.clone());
    let paired = pair(&server);
    let engine = device_engine(super::client::Paired {
        server: paired.server.clone(),
        credentials: paired.credentials.clone(),
    });
    let device = connection(paired);

    let started = device.choose_model(WHISPER).unwrap();
    assert_eq!(started.preparing.as_ref().unwrap().model, WHISPER);
    let downloading = until(&device, |models| {
        models
            .preparing
            .as_ref()
            .is_some_and(|preparing| preparing.downloaded_bytes > 0)
    });
    let preparing = downloading.preparing.unwrap();
    assert_eq!(preparing.stage, Stage::Downloading);
    assert_eq!(preparing.downloaded_bytes, WHISPER_BYTES / 4);
    assert_eq!(preparing.total_bytes, Some(WHISPER_BYTES));
    assert_eq!(preparing.fraction(), Some(0.25));
    assert_eq!(
        downloading.selected.as_deref(),
        Some("parakeet_v3"),
        "the Server-wide model changes only once the new one is here"
    );

    release.send(Ok(())).unwrap();
    let switched = until(&device, |models| models.preparing.is_none());
    assert_eq!(switched.selected.as_deref(), Some(WHISPER));
    assert_eq!(switched.error, None);
    let selection = TranscriptionSelection {
        model: TranscriptionModelId::WhisperLargeV3Turbo,
        language: "en".into(),
    };
    assert_eq!(
        *catalog.prepared.lock().unwrap(),
        std::slice::from_ref(&selection)
    );
    assert_eq!(*catalog.chosen.lock().unwrap(), [selection]);
    match device.check() {
        ServerState::Reachable(health) => assert_eq!(health.model.as_deref(), Some(WHISPER)),
        other => panic!("expected a reachable server, got {other:?}"),
    }
    let dictated = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(
        dictated.model,
        Some(TranscriptionModelId::WhisperLargeV3Turbo)
    );
}

#[test]
fn a_failed_download_says_why_and_keeps_the_server_wide_model() {
    let dir = TempDir::new("models-fail");
    let (catalog, release) = FakeCatalog::gated();
    let (server, _) = serve_with(&dir, "127.0.0.1:0".parse().unwrap(), catalog.clone());
    let device = connection(pair(&server));
    device.choose_model(WHISPER).unwrap();
    release.send(Err("the disk is full".into())).unwrap();
    let failed = until(&device, |models| models.preparing.is_none());
    assert_eq!(failed.error.as_deref(), Some("the disk is full"));
    assert_eq!(failed.selected.as_deref(), Some("parakeet_v3"));
    assert!(catalog.chosen.lock().unwrap().is_empty());
}

#[test]
fn a_newer_choice_replaces_one_still_downloading() {
    let dir = TempDir::new("models-replace");
    let (catalog, release) = FakeCatalog::gated();
    let (server, _) = serve_with(&dir, "127.0.0.1:0".parse().unwrap(), catalog.clone());
    let device = connection(pair(&server));
    device.choose_model(WHISPER).unwrap();
    until(&device, |models| {
        models
            .preparing
            .as_ref()
            .is_some_and(|preparing| preparing.downloaded_bytes > 0)
    });
    let replaced = device.choose_model("parakeet_v3").unwrap();
    assert_eq!(replaced.preparing.unwrap().model, "parakeet_v3");
    // The first download ends; only the newer choice may switch.
    release.send(Ok(())).unwrap();
    release.send(Ok(())).unwrap();
    let done = until(&device, |models| models.preparing.is_none());
    assert_eq!(done.selected.as_deref(), Some("parakeet_v3"));
    assert_eq!(
        catalog
            .chosen
            .lock()
            .unwrap()
            .iter()
            .map(|selection| selection.model)
            .collect::<Vec<_>>(),
        [TranscriptionModelId::ParakeetV3]
    );
}

#[test]
fn a_model_the_server_doesnt_offer_is_refused() {
    let dir = TempDir::new("models-unknown");
    let (server, _) = serve(&dir);
    let device = connection(pair(&server));
    let Err(Refused::Answered(reason)) = device.choose_model("cohere_transcribe_2") else {
        panic!("the server took a model it doesn't offer");
    };
    assert!(reason.contains("doesn't offer that model"), "{reason}");
    assert_eq!(device.models().unwrap().preparing, None);
}

#[test]
fn listing_models_needs_a_paired_device() {
    let dir = TempDir::new("models-unpaired");
    let (server, _) = serve(&dir);
    let paired = pair(&server);
    let forged: Credentials = serde_json::from_value(serde_json::json!({
        "fingerprint": paired.credentials.fingerprint,
        "deviceId": paired.credentials.device_id,
        "key": "00".repeat(32),
    }))
    .unwrap();
    let stranger = Connection::new(paired.server, forged, PROTOCOL_VERSION);
    assert!(matches!(stranger.models(), Err(Refused::Answered(_))));
    assert!(matches!(
        stranger.choose_model(WHISPER),
        Err(Refused::Answered(_))
    ));
}

#[test]
fn choosing_a_server_model_downloads_nothing_on_the_device() {
    let support = TempDir::new("models-device-support");
    // SAFETY: nextest runs each test in its own process, and nothing else
    // in this one reads the environment concurrently.
    unsafe { std::env::set_var("HEX_APPLICATION_SUPPORT_DIR", support.path()) };
    let _remote = crate::transcription::mode::remote_for_test();
    let server_dir = TempDir::new("models-device-server");
    let (catalog, release) = FakeCatalog::gated();
    let (server, _) = serve_with(&server_dir, "127.0.0.1:0".parse().unwrap(), catalog.clone());
    let device = connection(pair(&server));

    device.choose_model(WHISPER).unwrap();
    release.send(Ok(())).unwrap();
    until(&device, |models| {
        models.selected.as_deref() == Some(WHISPER)
    });

    assert_eq!(
        catalog.prepared.lock().unwrap().len(),
        1,
        "the server downloaded it"
    );
    assert!(
        files_in(support.path()).is_empty(),
        "choosing a server model wrote to the device"
    );
    let models = crate::app_paths::models_dir().unwrap();
    assert!(
        !models.exists() || files_in(&models).is_empty(),
        "a model file appeared on the device"
    );
}
