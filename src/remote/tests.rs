//! A real `hex serve` on loopback HTTPS, with a fake engine, paired from
//! the device-side client.

use std::time::Duration;

use super::TempDir;
use super::client::{self, Credentials, PairError, ServerState};
use super::pairing::Code;
use super::protocol::{Outdated, PROTOCOL_VERSION};
use super::serve::{CODE_LIFETIME, ServeConfig, Server};
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

fn serve_in(dir: &TempDir, code_lifetime: Duration, protocol: u32) -> Server {
    let (engine, _commands) = TranscriptionEngine::for_test_with_selection(
        TranscriptionSelection {
            model: TranscriptionModelId::ParakeetV3,
            language: "en".into(),
        },
        true,
    );
    Server::start(
        ServeConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            name: "Studio".into(),
            dir: dir.path().to_owned(),
            code_lifetime,
            protocol,
            catalog: std::sync::Arc::new(super::model_tests::FakeCatalog::default()),
        },
        engine,
    )
    .unwrap()
}

fn serve(dir: &TempDir) -> Server {
    serve_in(dir, CODE_LIFETIME, PROTOCOL_VERSION)
}

fn address(server: &Server) -> String {
    server.address().to_string()
}

fn pair(server: &Server) -> client::Paired {
    client::pair(
        &address(server),
        server.pairing_code().unwrap(),
        "Laptop",
        PROTOCOL_VERSION,
    )
    .unwrap()
}

#[test]
fn the_right_code_pairs_and_pins_the_servers_certificate() {
    let dir = TempDir::new("pair");
    let server = serve(&dir);
    let paired = pair(&server);
    assert_eq!(paired.server.name, "Studio");
    assert_eq!(paired.server.address, address(&server));
    assert_eq!(paired.server.fingerprint, server.fingerprint());
    match client::check(&paired.server, &paired.credentials, PROTOCOL_VERSION) {
        ServerState::Reachable(health) => {
            assert_eq!(health.name, "Studio");
            assert_eq!(health.protocol, PROTOCOL_VERSION);
            assert_eq!(health.model.as_deref(), Some("parakeet_v3"));
        }
        other => panic!("expected a reachable server, got {other:?}"),
    }
}

#[test]
fn a_wrong_code_fails_and_too_many_retire_the_code() {
    let dir = TempDir::new("wrong");
    let server = serve(&dir);
    let right = server.pairing_code().unwrap().clone();
    let wrong = Code::parse(if right == Code::parse("000000").unwrap() {
        "000001"
    } else {
        "000000"
    })
    .unwrap();
    for _ in 0..super::pairing::MAX_FAILURES {
        assert_eq!(
            client::pair(&address(&server), &wrong, "Laptop", PROTOCOL_VERSION).unwrap_err(),
            PairError::WrongCode
        );
    }
    assert_eq!(
        client::pair(&address(&server), &right, "Laptop", PROTOCOL_VERSION).unwrap_err(),
        PairError::CodeExpired
    );
}

#[test]
fn an_expired_or_used_code_fails_cleanly() {
    let dir = TempDir::new("expired");
    let expired = serve_in(&dir, Duration::ZERO, PROTOCOL_VERSION);
    assert_eq!(
        client::pair(
            &address(&expired),
            expired.pairing_code().unwrap(),
            "Laptop",
            PROTOCOL_VERSION
        )
        .unwrap_err(),
        PairError::CodeExpired
    );
    drop(expired);
    let server = serve(&dir);
    pair(&server);
    assert_eq!(
        client::pair(
            &address(&server),
            server.pairing_code().unwrap(),
            "Phone",
            PROTOCOL_VERSION
        )
        .unwrap_err(),
        PairError::CodeExpired,
        "one code pairs one device"
    );
}

#[test]
fn requests_without_a_valid_device_key_are_rejected() {
    let dir = TempDir::new("keys");
    let server = serve(&dir);
    let paired = pair(&server);
    let forged: Credentials = serde_json::from_value(serde_json::json!({
        "fingerprint": paired.credentials.fingerprint,
        "deviceId": paired.credentials.device_id,
        "key": "00".repeat(32),
    }))
    .unwrap();
    assert_eq!(
        client::check(&paired.server, &forged, PROTOCOL_VERSION),
        ServerState::Rejected
    );
    let unknown: Credentials = serde_json::from_value(serde_json::json!({
        "fingerprint": paired.credentials.fingerprint,
        "deviceId": "unknown",
        "key": "00".repeat(32),
    }))
    .unwrap();
    assert_eq!(
        client::check(&paired.server, &unknown, PROTOCOL_VERSION),
        ServerState::Rejected
    );
}

#[test]
fn pairings_and_the_certificate_survive_a_restart() {
    let dir = TempDir::new("restart");
    let paired = {
        let server = serve(&dir);
        pair(&server)
    };
    let server = serve(&dir);
    let moved = crate::app_settings::RemoteServer {
        address: address(&server),
        ..paired.server
    };
    assert!(matches!(
        client::check(&moved, &paired.credentials, PROTOCOL_VERSION),
        ServerState::Reachable(_)
    ));
}

#[test]
fn another_certificate_after_pairing_is_refused() {
    let paired = pair(&serve(&TempDir::new("pinned")));
    // Another server at the address the device paired with.
    let impostor = serve(&TempDir::new("impostor"));
    let redirected = crate::app_settings::RemoteServer {
        address: address(&impostor),
        ..paired.server
    };
    assert_eq!(
        client::check(&redirected, &paired.credentials, PROTOCOL_VERSION),
        ServerState::CertificateChanged
    );
}

#[test]
fn a_protocol_mismatch_names_the_side_to_update() {
    let dir = TempDir::new("newer");
    let newer = serve_in(&dir, CODE_LIFETIME, PROTOCOL_VERSION + 1);
    assert_eq!(
        client::pair(
            &address(&newer),
            newer.pairing_code().unwrap(),
            "Laptop",
            PROTOCOL_VERSION
        )
        .unwrap_err(),
        PairError::Outdated(Outdated::Device)
    );
    let paired = client::pair(
        &address(&newer),
        newer.pairing_code().unwrap(),
        "Laptop",
        PROTOCOL_VERSION + 1,
    )
    .unwrap();
    assert_eq!(
        client::check(&paired.server, &paired.credentials, PROTOCOL_VERSION),
        ServerState::Outdated(Outdated::Device)
    );
    assert_eq!(
        client::check(&paired.server, &paired.credentials, PROTOCOL_VERSION + 2),
        ServerState::Outdated(Outdated::Server)
    );
}

#[test]
fn a_stopped_server_is_unreachable() {
    let dir = TempDir::new("stopped");
    let server = serve(&dir);
    let paired = pair(&server);
    drop(server);
    assert!(matches!(
        client::check(&paired.server, &paired.credentials, PROTOCOL_VERSION),
        ServerState::Unreachable(_)
    ));
}

#[test]
fn saved_credentials_belong_to_one_server() {
    let dir = TempDir::new("credentials");
    let server = serve(&dir);
    let paired = pair(&server);
    let path = dir.path().join("device").join("remote-server-key.json");
    paired.credentials.save(&path).unwrap();
    assert!(Credentials::load_for(&path, server.fingerprint()).is_some());
    assert!(Credentials::load_for(&path, &"00".repeat(32)).is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "the device key is owner-only");
    }
}

#[test]
fn pairing_from_this_device_saves_its_key_and_names_the_server() {
    let dir = TempDir::new("pair-device");
    let server = serve(&dir);
    let keys = TempDir::new("pair-device-keys");
    let key_path = keys.path().join("remote-device.json");
    let code = server.pairing_code().unwrap().display();
    let paired = super::pair_device(
        &format!(" {} ", address(&server)),
        &code,
        Some("Laptop".into()),
        &key_path,
    )
    .unwrap();
    assert_eq!(paired.name, "Studio");
    assert_eq!(paired.fingerprint, server.fingerprint());
    assert!(
        Credentials::load_for(&key_path, &paired.fingerprint).is_some(),
        "the device key is saved for the pinned server"
    );

    let refused = super::pair_device(&address(&server), "12", None, &key_path).unwrap_err();
    assert!(
        format!("{refused:#}").contains("6 digits"),
        "a code that isn't one says so: {refused:#}"
    );
}
