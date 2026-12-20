//! Seam 3, Settings › General's Transcription row: switching modes both
//! ways, the size confirmation before a local download, Pairing from
//! Settings, Delete local models, and Forget this server. Nothing here
//! reaches a server, downloads, or touches this computer's models or keys:
//! a fixture records the host requests a window would send.

use super::remote_onboarding::names_a_field;
use super::*;
use crate::app_settings::TranscriptionMode;
use crate::rune_ui::accessibility_tests::node;
use crate::rune_ui::transcription_mode::Sheet;
use crate::transcription::models::TranscriptionModelId;

const LOCAL: usize = 0;
const REMOTE: usize = 1;

fn shows(rt: &Runtime<Ui>, text: &str) -> bool {
    texts(rt).iter().any(|shown| shown == text)
}

fn downloads(rt: &Runtime<Ui>) -> usize {
    sent(rt)
        .iter()
        .filter(|request| matches!(request, Request::ChooseModel { .. }))
        .count()
}

fn restarted(rt: &Runtime<Ui>) -> bool {
    sent(rt).iter().any(|request| {
        matches!(
            request,
            Request::Desktop(crate::desktop::host::DesktopAction::StartListening)
        )
    })
}

fn mode(rt: &Runtime<Ui>) -> TranscriptionMode {
    rt.state.settings.transcription_mode
}

/// The server the fixtures pair with.
fn studio() -> crate::app_settings::RemoteServer {
    crate::app_settings::RemoteServer {
        address: "studio.local:7323".into(),
        name: "Studio".into(),
        fingerprint: "00".repeat(32),
    }
}

/// General in Local mode with Studio still paired and a Model here.
fn local_with_server() -> Runtime<Ui> {
    let mut rt = runtime("transcription-remote", true, TALL_SIZE);
    rt.state.settings.transcription_mode = TranscriptionMode::Local;
    rt.invalidate();
    settle(&mut rt);
    rt
}

#[test]
fn the_row_offers_both_modes_with_accessible_names() {
    let rt = runtime("transcription-remote", true, TALL_SIZE);
    let select = node(&rt, "transcription-mode-select-control-trigger");
    assert_eq!(select["name"], "Transcription");
    assert!(shows(&rt, "On my server"), "{:?}", texts(&rt));
    assert!(shows(&rt, "Studio · studio.local:7323"));
    assert_eq!(
        node(&rt, "transcription-forget")["name"],
        "Forget this server"
    );
    assert_eq!(
        node(&rt, "transcription-delete-local")["name"],
        "Delete local models"
    );
    let size = crate::rune_ui::picker::bytes_label(
        crate::transcription::models::definition(TranscriptionModelId::ParakeetV3)
            .download_bytes()
            .unwrap(),
    );
    assert!(shows(&rt, &format!("{size} on this device")));
}

#[test]
fn remote_to_local_names_the_size_before_anything_downloads() {
    let mut rt = runtime("transcription-remote", true, TALL_SIZE);
    rt.state.picker.installed = Some(Vec::new());
    pick(&mut rt, "transcription-mode-select", LOCAL);
    assert!(rt.state.is_modal(Modal::Transcription(Sheet::ConfirmLocal)));
    let dialog = node(&rt, "transcription-dialog");
    assert_eq!(dialog["role"], "dialog");
    assert_eq!(dialog["name"], "Use local transcription?");
    let confirm = node(&rt, "transcription-confirm-local");
    assert_eq!(confirm["role"], "default-button");
    let name = confirm["name"].as_str().unwrap();
    assert!(
        name.starts_with("Download ") && (name.ends_with(" GB") || name.ends_with(" MB")),
        "the button names the size: {name}"
    );
    assert_eq!(downloads(&rt), 0, "asking downloads nothing");
    assert_eq!(mode(&rt), TranscriptionMode::Remote);

    tap(&mut rt, "transcription-cancel");
    assert!(rt.state.modal.is_none());
    assert_eq!(downloads(&rt), 0, "Cancel downloads nothing");
    assert_eq!(mode(&rt), TranscriptionMode::Remote);
}

#[test]
fn confirming_local_switches_and_only_then_downloads() {
    let mut rt = runtime("transcription-local", true, TALL_SIZE);
    assert_eq!(downloads(&rt), 0);
    tap(&mut rt, "transcription-confirm-local");
    assert!(rt.state.modal.is_none());
    assert_eq!(mode(&rt), TranscriptionMode::Local);
    assert_eq!(downloads(&rt), 1);
    assert!(restarted(&rt));
}

#[test]
fn local_to_remote_with_a_server_paired_switches_and_keeps_local_models() {
    let mut rt = local_with_server();
    assert!(
        rt.find("transcription-delete-local").is_none(),
        "Local mode offers no Delete local models"
    );
    pick(&mut rt, "transcription-mode-select", REMOTE);
    assert!(rt.state.modal.is_none(), "no Pairing while one is paired");
    assert_eq!(mode(&rt), TranscriptionMode::Remote);
    assert!(restarted(&rt));
    assert_eq!(downloads(&rt), 0);
    assert_eq!(
        rt.state.picker.installed,
        Some(vec![TranscriptionModelId::ParakeetV3]),
        "switching kept the local Model"
    );
    assert!(rt.find("transcription-delete-local").is_some());
}

#[test]
fn local_to_remote_without_a_server_pairs_first() {
    let mut rt = runtime("transcription-pair", true, TALL_SIZE);
    assert!(rt.state.is_modal(Modal::Transcription(Sheet::Pair)));
    assert_eq!(mode(&rt), TranscriptionMode::Local, "nothing switched yet");
    let dialog = node(&rt, "transcription-dialog");
    assert_eq!(dialog["name"], "Pair with your server");
    assert!(names_a_field(&rt, "Server address"));
    assert!(names_a_field(&rt, "Pairing code"));
    let confirm = node(&rt, "transcription-pair-confirm");
    assert_eq!(confirm["role"], "default-button");
    assert_eq!(confirm["name"], "Pair");

    tap(&mut rt, "transcription-pair-confirm");
    assert!(shows(&rt, "Pairing…"));
    let server = studio();
    crate::rune_ui::remote_onboarding::paired(&mut rt.state, server.clone());
    settle(&mut rt);
    assert!(rt.state.modal.is_none());
    assert_eq!(mode(&rt), TranscriptionMode::Remote);
    assert_eq!(rt.state.settings.remote_server, Some(server));
    assert!(restarted(&rt));
    assert_eq!(downloads(&rt), 0);
}

#[test]
fn the_pair_sheet_offers_servers_found_on_the_network() {
    let mut rt = runtime("transcription-pair", true, TALL_SIZE);
    rt.state.remote_setup.address = rune::TextEdit::new(String::new());
    rt.invalidate();
    settle(&mut rt);
    assert!(shows(&rt, "On this network"));
    assert!(shows(&rt, "Studio"));
    tap(&mut rt, "found-server-0-use");
    assert_eq!(rt.state.remote_setup.address.text, "192.0.2.7");
    assert!(
        rt.state.is_modal(Modal::Transcription(Sheet::Pair)),
        "the sheet still asks for the pairing code"
    );
    tap(&mut rt, "transcription-pair-confirm");
    assert!(shows(&rt, "Pairing…"));
}

#[test]
fn cancelling_pairing_drops_its_answer() {
    let mut rt = runtime("transcription-pair", true, TALL_SIZE);
    tap(&mut rt, "transcription-pair-confirm");
    tap(&mut rt, "transcription-cancel");
    assert!(rt.state.modal.is_none());
    assert!(!rt.state.remote_setup.pairing());
    let server = studio();
    crate::rune_ui::remote_onboarding::paired(&mut rt.state, server);
    assert_eq!(mode(&rt), TranscriptionMode::Local);
    assert_eq!(rt.state.settings.remote_server, None);
    assert_eq!(saved(&rt), 0);
}

#[test]
fn delete_local_models_asks_then_removes_them() {
    let mut rt = runtime("transcription-remote", true, TALL_SIZE);
    tap(&mut rt, "transcription-delete-local");
    assert_eq!(
        rt.state.picker.installed,
        Some(vec![TranscriptionModelId::ParakeetV3]),
        "the first press only asks"
    );
    assert_eq!(
        node(&rt, "transcription-delete-local-confirm")["name"],
        "Delete"
    );
    tap(&mut rt, "transcription-delete-local-confirm");
    assert_eq!(rt.state.picker.installed, Some(Vec::new()));
    assert!(rt.find("transcription-local-models").is_none());
    assert_eq!(mode(&rt), TranscriptionMode::Remote);
    assert_eq!(downloads(&rt), 0);
}

#[test]
fn forget_this_server_asks_then_ends_the_pairing() {
    let mut rt = runtime("transcription-remote", true, TALL_SIZE);
    tap(&mut rt, "transcription-forget");
    assert!(
        rt.state.settings.remote_server.is_some(),
        "the first press only asks"
    );
    tap(&mut rt, "transcription-forget-cancel");
    assert!(rt.state.settings.remote_server.is_some());

    tap(&mut rt, "transcription-forget");
    tap(&mut rt, "transcription-forget-confirm");
    assert_eq!(rt.state.settings.remote_server, None);
    assert_eq!(saved(&rt), 1);
    assert!(restarted(&rt), "the listener reads No server paired");
    assert!(shows(&rt, "No server paired"), "{:?}", texts(&rt));
    assert!(rt.find("transcription-pair").is_some());
}

#[test]
fn transcription_mode_goldens() {
    let _goldens = Goldens::collect();
    for dark in [true, false] {
        for scene in [
            "transcription-remote",
            "transcription-pair",
            "transcription-local",
        ] {
            check_golden(scene, dark, PANE_SIZE);
        }
    }
}
