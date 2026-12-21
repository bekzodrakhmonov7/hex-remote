//! Seam 3, Server unreachable: the listener's status, and the prompt the
//! dictation shortcut opens while Remote mode's server doesn't answer.
//! Nothing here reaches a server or downloads: a fixture records requests.

use super::*;
use crate::app_settings::TranscriptionMode;

fn shows(rt: &Runtime<Ui>, text: &str) -> bool {
    texts(rt).iter().any(|shown| shown == text)
}

fn downloads(rt: &Runtime<Ui>) -> usize {
    sent(rt)
        .iter()
        .filter(|request| matches!(request, Request::ChooseModel { .. }))
        .count()
}

#[test]
fn the_listener_card_says_server_unreachable() {
    let rt = runtime("server-unreachable-status", true, PANE_SIZE);
    assert!(shows(&rt, "Server unreachable"), "{:?}", texts(&rt));
    assert!(
        shows(&rt, "Press F12 to retry or use local instead"),
        "{:?}",
        texts(&rt)
    );
}

#[test]
fn the_prompt_offers_retry_settings_and_local_with_accessible_names() {
    let rt = runtime("server-unreachable", true, PANE_SIZE);
    let dialog = crate::rune_ui::accessibility_tests::node(&rt, "server-unreachable-dialog");
    assert_eq!(dialog["role"], "dialog");
    assert_eq!(dialog["name"], "Server unreachable");
    // Retry is the one accent Primary button, and Enter presses it.
    for (key, name, role) in [
        ("server-unreachable-retry", "Retry", "default-button"),
        ("server-unreachable-settings", "Open settings", "button"),
        (
            "server-unreachable-use-local",
            "Use local instead",
            "button",
        ),
    ] {
        let button = crate::rune_ui::accessibility_tests::node(&rt, key);
        assert_eq!(button["role"], role, "{key}");
        assert_eq!(button["name"], name, "{key}");
    }
    assert!(shows(
        &rt,
        "Hex can't reach Studio. Check that the server is on and running hex serve, then retry."
    ));
    assert!(shows(
        &rt,
        "Your last dictation is held in memory until you retry. Hex never saves it to disk."
    ));
}

#[test]
fn retry_waits_on_the_server_and_asks_the_host_for_nothing() {
    let mut rt = runtime("server-unreachable", true, PANE_SIZE);
    tap(&mut rt, "server-unreachable-retry");
    assert!(rt.state.is_modal(Modal::ServerUnreachable));
    assert!(shows(&rt, "Checking…"));
    assert!(sent(&rt).is_empty());
    assert_eq!(saved(&rt), 0);
}

#[test]
fn a_press_during_retry_leaves_the_prompt_waiting_on_it() {
    let mut rt = runtime("server-unreachable", true, PANE_SIZE);
    tap(&mut rt, "server-unreachable-retry");
    crate::rune_ui::server_unreachable::open(&mut rt.state);
    assert!(
        rt.state.server_prompt.retrying,
        "a second Retry could start"
    );
}

#[test]
fn open_settings_closes_the_prompt_on_general() {
    let mut rt = runtime("server-unreachable", true, PANE_SIZE);
    rt.state.pane = Pane::History;
    tap(&mut rt, "server-unreachable-settings");
    assert!(!rt.state.is_modal(Modal::ServerUnreachable));
    assert_eq!(rt.state.pane, Pane::General);
    assert!(sent(&rt).is_empty());
}

#[test]
fn use_local_instead_names_the_download_before_anything_downloads() {
    let mut rt = runtime("server-unreachable", true, PANE_SIZE);
    rt.state.picker.installed = Some(Vec::new());
    tap(&mut rt, "server-unreachable-use-local");
    assert!(rt.state.is_modal(Modal::ServerUnreachable));
    let bytes = crate::transcription::models::validate(&rt.state.settings.transcription)
        .unwrap()
        .download_bytes()
        .unwrap();
    assert!(bytes > 0);
    let confirm =
        crate::rune_ui::accessibility_tests::node(&rt, "server-unreachable-confirm-local");
    let name = confirm["name"].as_str().unwrap();
    assert!(
        name.starts_with("Download ") && (name.ends_with(" GB") || name.ends_with(" MB")),
        "the button names the size: {name}"
    );
    assert_eq!(downloads(&rt), 0, "asking downloads nothing");
    assert_eq!(saved(&rt), 0);
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Remote
    );
}

#[test]
fn cancelling_use_local_downloads_nothing_and_stays_remote() {
    let mut rt = runtime("server-unreachable-local", true, PANE_SIZE);
    tap(&mut rt, "server-unreachable-cancel");
    assert!(rt.state.is_modal(Modal::ServerUnreachable));
    assert!(
        rt.find("server-unreachable-retry").is_some(),
        "back to the choice"
    );
    assert!(sent(&rt).is_empty(), "nothing downloads");
    assert_eq!(saved(&rt), 0);
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Remote
    );
}

#[test]
fn confirming_use_local_switches_to_local_then_downloads_the_model() {
    let mut rt = runtime("server-unreachable-local", true, PANE_SIZE);
    tap(&mut rt, "server-unreachable-confirm-local");
    assert_eq!(saved(&rt), 1);
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Local
    );
    let selection = rt.state.settings.transcription.clone();
    assert_eq!(
        sent(&rt),
        [
            Request::Desktop(DesktopAction::StopListening),
            Request::ChooseModel {
                model: selection.model,
                language: selection.language,
            },
            Request::Desktop(DesktopAction::StartListening),
        ]
    );
    assert!(!rt.state.is_modal(Modal::ServerUnreachable));
    assert_eq!(rt.state.pane, Pane::General);
}

#[test]
fn a_model_already_here_switches_without_a_download_size() {
    let mut rt = runtime("server-unreachable", true, PANE_SIZE);
    rt.state.picker.installed = Some(vec![rt.state.settings.transcription.model]);
    tap(&mut rt, "server-unreachable-use-local");
    let confirm =
        crate::rune_ui::accessibility_tests::node(&rt, "server-unreachable-confirm-local");
    assert_eq!(confirm["name"], "Use local");
}

#[test]
fn server_unreachable_goldens() {
    let _goldens = Goldens::collect();
    for dark in [true, false] {
        for scene in [
            "server-unreachable-status",
            "server-unreachable",
            "server-unreachable-local",
        ] {
            check_golden(scene, dark, PANE_SIZE);
        }
    }
}
