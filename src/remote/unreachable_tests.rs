//! Seam 1, Server unreachable: a device engine in Remote mode against a real
//! `hex serve` on loopback HTTPS that stops and comes back. What the person
//! sees (listener status, the hotkey's prompt) and what happens to a clip
//! whose upload failed (held in memory, retried, never written down).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::TempDir;
use super::client::Connection;
use super::dictation_tests::{files_in, no_local_model, one_second, pair, serve, serve_at};
use super::link::{Link, Retried};
use super::protocol::PROTOCOL_VERSION;
use crate::desktop::host::ListenerStatus;
use crate::transcription::engine::{Offline, TranscriptionEngine};

/// A local model that would answer, so a silent fallback to it would make
/// the dictation succeed. `ran` says whether it was ever asked.
fn local_model_that_works(ran: &Arc<AtomicBool>) -> Offline {
    let ran = ran.clone();
    Box::new(move |_, _| {
        ran.store(true, Ordering::Release);
        Ok(crate::transcription::Heard::new("local text".into(), None))
    })
}

fn linked_engine(paired: super::client::Paired, link: &Arc<Link>) -> TranscriptionEngine {
    TranscriptionEngine::start_remote_linked(
        Connection::new(paired.server, paired.credentials, PROTOCOL_VERSION),
        link.clone(),
    )
    .unwrap()
}

#[test]
fn a_failed_upload_is_held_in_memory_and_retried_once_the_server_is_back() {
    let support = TempDir::new("held-support");
    // SAFETY: nextest runs each test in its own process, and nothing else
    // in this one reads the environment concurrently.
    unsafe { std::env::set_var("HEX_APPLICATION_SUPPORT_DIR", support.path()) };
    let dir = TempDir::new("held");
    let (server, _) = serve(&dir);
    let address = server.address();
    let link = Arc::new(Link::default());
    let engine = linked_engine(pair(&server), &link);
    drop(server);

    let local = Arc::new(AtomicBool::new(false));
    let error = engine
        .finish_with(None, one_second(0.5), local_model_that_works(&local))
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(
        !local.load(Ordering::Acquire),
        "an unreachable server fell back to the local model"
    );
    assert!(error.contains("“Studio” is unreachable"), "{error}");
    assert_eq!(
        crate::desktop::activity::failure_explanation(&error),
        "Server unreachable. Your dictation is held in memory for Retry.",
        "the HUD says what to do"
    );
    assert!(link.unreachable());
    assert!(link.holding(), "the failed clip is held for Retry");
    assert!(
        files_in(support.path()).is_empty(),
        "the held clip was written to disk"
    );

    // Retry while the server is still away keeps the clip.
    assert!(matches!(link.retry(), Retried::Unreachable(_)));
    assert!(link.holding());

    let (_server, heard) = serve_at(&dir, address);
    assert_eq!(
        link.retry(),
        Retried::Transcribed("16000 samples, loudest 0.50".into())
    );
    assert!(!link.unreachable());
    assert!(!link.holding(), "a retried clip is let go");
    assert_eq!(heard.lock().unwrap().len(), 1, "one retry, one request");
    assert!(files_in(support.path()).is_empty());
    assert!(!local.load(Ordering::Acquire), "Retry used the local model");
}

#[test]
fn a_clip_the_server_refused_is_not_held() {
    let dir = TempDir::new("refused");
    let (server, _) = serve(&dir);
    let paired = pair(&server);
    // The server answers, but on another protocol: sending the clip again
    // can't go differently, so nothing is held and nothing is unreachable.
    let link = Arc::new(Link::default());
    let engine = TranscriptionEngine::start_remote_linked(
        Connection::new(paired.server, paired.credentials, PROTOCOL_VERSION + 1),
        link.clone(),
    )
    .unwrap();
    engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(!link.holding());
    assert!(!link.unreachable());
}

#[test]
fn a_stopped_engine_leaves_nothing_held_or_unreachable() {
    let dir = TempDir::new("stopped");
    let (server, _) = serve(&dir);
    let link = Arc::new(Link::default());
    let engine = linked_engine(pair(&server), &link);
    drop(server);
    engine
        .finish_with(None, one_second(0.5), no_local_model())
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(link.unreachable() && link.holding());
    // Use local instead stops the Remote engine.
    drop(engine);
    assert!(
        !link.unreachable(),
        "Local mode would show Server unreachable"
    );
    assert!(!link.holding(), "the held clip outlived its engine");
    link.probe();
    assert!(!link.unreachable());
    assert_eq!(link.retry(), Retried::NotPaired);
}

#[test]
fn retry_with_nothing_held_only_checks_the_server() {
    let dir = TempDir::new("retry-empty");
    let (server, heard) = serve(&dir);
    let link = Arc::new(Link::default());
    let _engine = linked_engine(pair(&server), &link);
    assert_eq!(link.retry(), Retried::Reachable);
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn a_probe_shows_server_unreachable_in_place_of_enabled() {
    let dir = TempDir::new("probe");
    let (server, _) = serve(&dir);
    let address = server.address();
    let link = Arc::new(Link::default());
    let _engine = linked_engine(pair(&server), &link);

    link.probe();
    assert_eq!(
        link.status(ListenerStatus::Enabled),
        ListenerStatus::Enabled
    );

    drop(server);
    link.probe();
    assert_eq!(
        link.status(ListenerStatus::Enabled),
        ListenerStatus::ServerUnreachable
    );
    // A dictation already under way keeps its own status.
    assert_eq!(
        link.status(ListenerStatus::Transcribing),
        ListenerStatus::Transcribing
    );

    let (_server, _) = serve_at(&dir, address);
    link.probe();
    assert_eq!(
        link.status(ListenerStatus::Enabled),
        ListenerStatus::Enabled
    );
}

#[test]
fn the_hotkey_opens_the_prompt_instead_of_recording_while_unreachable() {
    let dir = TempDir::new("hotkey");
    let (server, heard) = serve(&dir);
    let link = Arc::new(Link::default());
    let engine = linked_engine(pair(&server), &link);

    assert!(!link.refuses_dictation(), "a reachable server records");
    assert!(!link.take_prompt());

    drop(server);
    link.probe();
    assert!(link.refuses_dictation(), "the hotkey records into nowhere");
    assert!(link.take_prompt(), "the hotkey asks for the prompt");
    assert!(!link.take_prompt(), "once per press");
    // Nothing was sent, and nothing ran locally.
    assert!(!link.holding());
    assert!(heard.lock().unwrap().is_empty());
    drop(engine);
}

#[test]
fn a_local_device_never_refuses_or_shows_the_server() {
    let link = Link::default();
    assert!(!link.unreachable());
    assert!(!link.refuses_dictation());
    assert_eq!(
        link.status(ListenerStatus::Enabled),
        ListenerStatus::Enabled
    );
    assert_eq!(link.retry(), Retried::NotPaired);
}
