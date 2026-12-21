//! Seam 1: ending a Pairing from either side. `hex serve revoke` on the
//! server refuses the device's next request as unpaired; Forget on the
//! device removes its key and the pinned server.

use super::TempDir;
use super::client::{self, Connection, Credentials, ServerState};
use super::dictation_tests::{device_engine, no_local_model, one_second, pair, serve};
use super::protocol::PROTOCOL_VERSION;
use super::server_files::{Devices, Revocation};
use crate::app_settings::{AppSettings, TranscriptionMode};
use crate::transcription::engine::TranscriptionEngine;

#[test]
fn the_server_lists_its_paired_devices() {
    let dir = TempDir::new("devices");
    let (server, _) = serve(&dir);
    let paired = pair(&server);
    let devices = Devices::load(dir.path()).unwrap().list().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "Laptop");
    assert_eq!(devices[0].id, paired.credentials.device_id);
}

#[test]
fn a_revoked_device_is_refused_as_no_longer_paired() {
    let dir = TempDir::new("revoke");
    let (server, heard) = serve(&dir);
    let paired = pair(&server);
    let (remote, credentials) = (paired.server.clone(), paired.credentials.clone());
    let engine = device_engine(paired);
    engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap();

    // As `hex serve revoke Laptop` does, beside the running server.
    let Revocation::Revoked(revoked) = Devices::load(dir.path()).unwrap().revoke("Laptop").unwrap()
    else {
        panic!("Laptop wasn't revoked");
    };
    assert_eq!(revoked.id, credentials.device_id);

    let error = engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.contains("no longer paired"), "{error}");
    assert_eq!(heard.lock().unwrap().len(), 1, "no audio after revocation");
    let state = client::check(&remote, &credentials, PROTOCOL_VERSION);
    assert_eq!(state, ServerState::Rejected);
    assert!(state.message().contains("no longer paired"));
    assert_eq!(state.label(), "not-paired");
}

#[test]
fn forget_removes_the_key_and_the_pinned_server() {
    let dir = TempDir::new("forget");
    let (server, heard) = serve(&dir);
    let paired = pair(&server);
    let key = dir.path().join("device").join("remote-server-key.json");
    paired.credentials.save(&key).unwrap();
    let settings = AppSettings {
        transcription_mode: TranscriptionMode::Remote,
        remote_server: Some(paired.server.clone()),
        ..Default::default()
    };
    // A Hex already running, dictating through the paired server.
    let running = TranscriptionEngine::start_remote(
        Connection::new(paired.server, paired.credentials, PROTOCOL_VERSION).saved_at(key.clone()),
    )
    .unwrap();

    let mut saved = None;
    super::forget(&settings, &key, |after| {
        saved = Some(after.clone());
        Ok(())
    })
    .unwrap();
    let forgotten = saved.expect("forget saves the settings");
    assert!(!key.exists(), "the device key is gone");
    assert_eq!(forgotten.remote_server, None);
    assert_eq!(forgotten.transcription_mode, TranscriptionMode::Remote);
    assert!(forgotten.no_server_paired());
    let Some(Err(error)) = super::device_engine(
        forgotten.transcription_mode,
        forgotten.remote_server.as_ref(),
    ) else {
        panic!("a forgotten server still started an engine");
    };
    assert!(error.to_string().contains("No Remote server is paired"));

    let error = running
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.contains("forgot its Remote server"), "{error}");
    assert!(
        heard.lock().unwrap().is_empty(),
        "no audio after forgetting"
    );
    // Forgetting again, or with nothing paired, is not an error.
    super::forget(&forgotten, &key, |_| Ok(())).unwrap();
}

#[test]
fn a_forget_whose_settings_cant_be_saved_keeps_the_pairing_whole() {
    let dir = TempDir::new("forget-unsaved");
    let (server, _) = serve(&dir);
    let paired = pair(&server);
    let key = dir.path().join("device").join("remote-server-key.json");
    paired.credentials.save(&key).unwrap();
    let settings = AppSettings {
        transcription_mode: TranscriptionMode::Remote,
        remote_server: Some(paired.server),
        ..Default::default()
    };
    assert!(
        super::forget(&settings, &key, |_| Err(color_eyre::eyre::eyre!(
            "read-only"
        )))
        .is_err()
    );
    assert!(Credentials::load_for(&key, server.fingerprint()).is_some());
}
