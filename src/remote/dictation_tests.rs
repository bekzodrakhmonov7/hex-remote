//! Seam 1: a device's engine in Remote mode against a real `hex serve` on
//! loopback HTTPS whose engine is a fake. Dictation hands the engine its
//! clip exactly as in Local mode; the text comes back from the server.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::TempDir;
use super::client::{self, Connection, Credentials};
use super::model_tests::FakeCatalog;
use super::protocol::PROTOCOL_VERSION;
use super::serve::{CODE_LIFETIME, ServeConfig, Server};
use super::server_models::Catalog;
use crate::app_settings::{AppSettings, TranscriptionMode};
use crate::transcription::engine::{Offline, Source, TranscriptionEngine};
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

/// A server whose fake engine says how many samples it heard and how loud
/// the loudest was, and keeps every clip it was given for the test to read.
pub(crate) fn serve(dir: &TempDir) -> (Server, Arc<Mutex<Vec<Vec<f32>>>>) {
    serve_at(dir, "127.0.0.1:0".parse().unwrap())
}

/// [`serve`] listening at `bind`, so a test can bring a stopped server back
/// where its devices paired with it.
pub(crate) fn serve_at(
    dir: &TempDir,
    bind: std::net::SocketAddr,
) -> (Server, Arc<Mutex<Vec<Vec<f32>>>>) {
    serve_with(dir, bind, Arc::new(FakeCatalog::default()))
}

/// [`serve_at`] offering `catalog`'s Models.
pub(super) fn serve_with(
    dir: &TempDir,
    bind: std::net::SocketAddr,
    catalog: Arc<dyn Catalog>,
) -> (Server, Arc<Mutex<Vec<Vec<f32>>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let engine = TranscriptionEngine::fake(
        TranscriptionSelection {
            model: TranscriptionModelId::ParakeetV3,
            language: "en".into(),
        },
        Box::new({
            let heard = heard.clone();
            move |clip| {
                let loudest = clip.iter().fold(0.0_f32, |loudest, s| loudest.max(s.abs()));
                let text = format!(" {} samples, loudest {loudest:.2} ", clip.len());
                heard.lock().unwrap().push(clip);
                Ok(text)
            }
        }),
    );
    let server = Server::start(
        ServeConfig {
            bind,
            name: "Studio".into(),
            dir: dir.path().to_owned(),
            code_lifetime: CODE_LIFETIME,
            protocol: PROTOCOL_VERSION,
            catalog,
        },
        engine,
    )
    .unwrap();
    (server, heard)
}

pub(crate) fn pair(server: &Server) -> client::Paired {
    client::pair(
        &server.address().to_string(),
        server.pairing_code().unwrap(),
        "Laptop",
        PROTOCOL_VERSION,
    )
    .unwrap()
}

/// This device in Remote mode, paired with a fresh `hex serve` whose files
/// live in `server_dir`, its key saved where Hex looks for it under `support`
/// and the server published as settings would. Remote mode lasts as long as
/// the returned guard.
pub(crate) fn remote_device(
    support: &TempDir,
    server_dir: &TempDir,
) -> (
    Server,
    Arc<Mutex<Vec<Vec<f32>>>>,
    crate::transcription::mode::RemoteGuard,
) {
    // SAFETY: nextest runs each test in its own process, and nothing else
    // in this one reads the environment concurrently.
    unsafe { std::env::set_var("HEX_APPLICATION_SUPPORT_DIR", support.path()) };
    let remote = crate::transcription::mode::remote_for_test();
    let (server, heard) = serve(server_dir);
    let paired = pair(&server);
    paired
        .credentials
        .save(&Credentials::default_path().unwrap())
        .unwrap();
    crate::transcription::mode::set_paired(Some(&paired.server));
    (server, heard, remote)
}

pub(super) fn device_engine(paired: client::Paired) -> TranscriptionEngine {
    TranscriptionEngine::start_remote(Connection::new(
        paired.server,
        paired.credentials,
        PROTOCOL_VERSION,
    ))
    .unwrap()
}

/// The device's local offline path: in Remote mode it must never run.
pub(super) fn no_local_model() -> Offline {
    Box::new(|_, _| panic!("Remote mode ran a local model"))
}

pub(crate) fn one_second(level: f32) -> Vec<f32> {
    vec![level; 16_000]
}

pub(crate) fn files_in(dir: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    files
}

#[test]
fn remote_dictation_returns_the_servers_text() {
    let dir = TempDir::new("dictate");
    let (server, heard) = serve(&dir);
    let engine = device_engine(pair(&server));

    let dictated = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(dictated.text, "16000 samples, loudest 0.50");
    assert_eq!(dictated.model, Some(TranscriptionModelId::ParakeetV3));
    assert_eq!(dictated.source, Source::Offline);
    let clips = heard.lock().unwrap();
    assert_eq!(clips.len(), 1, "one dictation, one request");
    assert!(clips[0].iter().all(|sample| (sample - 0.5).abs() < 1e-4));
}

#[test]
fn a_device_engine_streams_nothing_and_holds_no_model() {
    let dir = TempDir::new("no-stream");
    let (server, _) = serve(&dir);
    let engine = device_engine(pair(&server));
    // Dictation on every OS asks for these first; with none, it finishes
    // with the whole clip, which goes to the server.
    assert!(engine.begin_ignoring_head(0).is_none());
    assert!(engine.begin_pause_chunks().is_none());
    assert!(engine.begin_yielding().is_none());
    assert_eq!(engine.held_selection(), None);
    let foreground = engine
        .foreground(one_second(0.25), no_local_model())
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(foreground.text, "16000 samples, loudest 0.25");
}

#[test]
fn the_server_keeps_no_audio_or_transcripts() {
    let dir = TempDir::new("keeps-nothing");
    let (server, _) = serve(&dir);
    let engine = device_engine(pair(&server));
    let before = files_in(dir.path());
    for level in [0.1, 0.2, 0.3] {
        engine
            .finish_with(None, one_second(level), no_local_model())
            .unwrap()
            .wait()
            .unwrap();
    }
    assert_eq!(
        files_in(dir.path()),
        before,
        "dictation wrote to the server's folder"
    );
}

#[test]
fn an_unreachable_server_fails_the_dictation_without_a_local_fallback() {
    let dir = TempDir::new("unreachable");
    let (server, heard) = serve(&dir);
    let engine = device_engine(pair(&server));
    drop(server);
    let error = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.contains("“Studio” is unreachable"), "{error}");
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn a_device_the_server_doesnt_know_is_refused_before_any_audio_is_heard() {
    let dir = TempDir::new("unknown");
    let (server, heard) = serve(&dir);
    let paired = pair(&server);
    let forged: Credentials = serde_json::from_value(serde_json::json!({
        "fingerprint": paired.credentials.fingerprint,
        "deviceId": paired.credentials.device_id,
        "key": "00".repeat(32),
    }))
    .unwrap();
    let engine =
        TranscriptionEngine::start_remote(Connection::new(paired.server, forged, PROTOCOL_VERSION))
            .unwrap();
    let error = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.contains("no longer paired"), "{error}");
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn a_protocol_mismatch_names_the_side_to_update_before_any_audio_is_heard() {
    let dir = TempDir::new("mismatch");
    let (server, heard) = serve(&dir);
    let paired = pair(&server);
    let newer = TranscriptionEngine::start_remote(Connection::new(
        paired.server,
        paired.credentials,
        PROTOCOL_VERSION + 1,
    ))
    .unwrap();
    let error = newer
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.contains("Update Hex on the server"), "{error}");
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn remote_mode_dictates_with_no_model_or_speech_detector_on_the_device() {
    let support = TempDir::new("device-support");
    // SAFETY: nextest runs each test in its own process, and nothing else
    // in this one reads the environment concurrently.
    unsafe { std::env::set_var("HEX_APPLICATION_SUPPORT_DIR", support.path()) };
    let _remote = crate::transcription::mode::remote_for_test();
    let server_dir = TempDir::new("device-server");
    let (server, _) = serve(&server_dir);
    let paired = pair(&server);
    paired
        .credentials
        .save(&Credentials::default_path().unwrap())
        .unwrap();
    let settings = AppSettings {
        transcription_mode: TranscriptionMode::Remote,
        remote_server: Some(paired.server),
        ..Default::default()
    };

    let engine = super::device_engine(settings.transcription_mode, settings.remote_server.as_ref())
        .expect("Remote mode starts a remote engine")
        .unwrap();
    let dictated = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(dictated.text, "16000 samples, loudest 0.50");

    assert_eq!(
        files_in(support.path()),
        BTreeSet::from(["remote-server-key.json".to_owned()]),
        "the device holds only its key for the server"
    );
    let models = crate::app_paths::models_dir().unwrap();
    assert!(
        !models.exists() || files_in(&models).is_empty(),
        "a model or speech detector file appeared on the device"
    );
}

#[test]
fn only_remote_mode_starts_a_remote_engine() {
    assert!(super::device_engine(TranscriptionMode::Local, None).is_none());
    let Some(Err(error)) = super::device_engine(TranscriptionMode::Remote, None) else {
        panic!("Remote mode without a server started an engine");
    };
    assert!(error.to_string().contains("No Remote server is paired"));
}
