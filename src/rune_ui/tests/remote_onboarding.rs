//! Seam 3, the first launch's choice of Transcription mode and its Remote
//! steps, in the window: what each screen shows and asks for, that nothing
//! downloads on this device before "On this device", and that Back returns
//! to the choice from every Remote step. Fixtures reach no server.

use super::*;
use crate::app_settings::TranscriptionMode;
use crate::desktop::onboarding::Step;
use crate::rune_ui::accessibility_tests::node;

/// The choice, then every Remote step, as scenes.
pub(super) const SCENES: &[&str] = &[
    "onboarding-choice",
    "onboarding-remote-guide",
    "onboarding-remote-address",
    "onboarding-remote-address-unsearchable",
    "onboarding-remote-code",
    "onboarding-remote-code-failed",
    "onboarding-remote-model",
];

fn step(rt: &Runtime<Ui>) -> Option<Step> {
    rt.state.tour.as_ref().map(|tour| tour.flow.step())
}

fn downloads(rt: &Runtime<Ui>) -> Vec<&Request> {
    sent(rt)
        .iter()
        .filter(|request| matches!(request, Request::ChooseModel { .. }))
        .collect()
}

/// Whether a text field in `rt`'s accessibility tree is named `name`.
pub(super) fn names_a_field(rt: &Runtime<Ui>, name: &str) -> bool {
    fn walk(node: &serde_json::Value, name: &str) -> bool {
        (node["role"] == "text-input" && node["name"] == name)
            || node["children"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|child| walk(child, name))
    }
    walk(&rt.accessibility_json(), name)
}

#[test]
fn a_new_install_chooses_before_anything_downloads() {
    let mut rt = runtime("onboarding-choice", true, PANE_SIZE);
    settle(&mut rt);
    assert_eq!(step(&rt), Some(Step::Choose));
    assert!(
        rt.state.first_run.is_none(),
        "the story waits for the choice"
    );
    assert!(downloads(&rt).is_empty(), "downloaded: {:?}", sent(&rt));
    let dialog = node(&rt, "first-choice");
    assert_eq!(dialog["role"], "dialog");
    let local = node(&rt, "choose-local-button");
    assert_eq!(local["name"], "On this device");
    let remote = node(&rt, "choose-remote-button");
    assert_eq!(remote["name"], "On my server");

    tap(&mut rt, "choose-local-button");
    settle(&mut rt);
    assert!(rt.find("first-choice").is_none());
    assert!(
        rt.state.first_run.is_some(),
        "Local plays the tour as always"
    );
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Local
    );
    assert_eq!(
        downloads(&rt).len(),
        1,
        "and downloads its model: {:?}",
        sent(&rt)
    );
}

#[test]
fn the_remote_path_downloads_nothing_here() {
    let mut rt = runtime("onboarding-choice", true, PANE_SIZE);
    tap(&mut rt, "choose-remote-button");
    assert_eq!(step(&rt), Some(Step::RemoteGuide));
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Remote
    );
    assert!(texts(&rt).contains(&"hex serve".to_owned()));
    tap(&mut rt, "copy-serve-command");
    assert!(texts(&rt).contains(&"Copied".to_owned()));
    tap(&mut rt, "remote-continue");
    assert_eq!(step(&rt), Some(Step::RemoteAddress));
    for scene in SCENES {
        let mut rt = runtime(scene, true, PANE_SIZE);
        settle(&mut rt);
        assert!(
            downloads(&rt).is_empty(),
            "{scene} downloaded: {:?}",
            sent(&rt)
        );
    }
}

#[test]
fn back_returns_to_the_choice_from_every_remote_step() {
    for scene in &SCENES[1..] {
        let mut rt = runtime(scene, true, PANE_SIZE);
        let back = node(&rt, "remote-back");
        assert_eq!(back["name"], "Back", "{scene}");
        tap(&mut rt, "remote-back");
        assert_eq!(step(&rt), Some(Step::Choose), "{scene}");
        assert!(rt.find("choose-local-button").is_some(), "{scene}");
        assert!(downloads(&rt).is_empty(), "{scene}: {:?}", sent(&rt));
    }
}

#[test]
fn the_address_is_needed_before_the_code() {
    let mut rt = runtime("onboarding-remote-address", true, PANE_SIZE);
    assert!(names_a_field(&rt, "Server address"));
    rt.update(|ui, _| ui.remote_setup.address = rune::TextEdit::new(String::new()));
    settle(&mut rt);
    tap(&mut rt, "remote-continue");
    assert_eq!(step(&rt), Some(Step::RemoteAddress), "nothing typed yet");
    rt.update(|ui, _| ui.remote_setup.address = rune::TextEdit::new("studio.local".to_owned()));
    settle(&mut rt);
    tap(&mut rt, "remote-continue");
    assert_eq!(step(&rt), Some(Step::RemoteCode));
}

#[test]
fn a_server_found_on_the_network_fills_in_its_address() {
    let mut rt = runtime("onboarding-remote-address", true, PANE_SIZE);
    for shown in ["On this network", "Studio", "192.0.2.7"] {
        assert!(texts(&rt).contains(&shown.to_owned()), "{:?}", texts(&rt));
    }
    let use_it = node(&rt, "found-server-0-use");
    assert_eq!(use_it["name"], "Use");
    tap(&mut rt, "found-server-0-use");
    assert_eq!(rt.state.remote_setup.address.text, "192.0.2.7");
    assert_eq!(step(&rt), Some(Step::RemoteCode), "on to its pairing code");
    assert!(
        texts(&rt).iter().any(|text| text.contains("192.0.2.7")),
        "{:?}",
        texts(&rt)
    );
    assert!(downloads(&rt).is_empty(), "{:?}", sent(&rt));
}

#[test]
fn a_search_that_could_not_start_leaves_the_typed_address() {
    let mut rt = runtime("onboarding-remote-address-unsearchable", true, PANE_SIZE);
    assert!(
        texts(&rt).contains(
            &"Couldn't look for servers on this network. Type the address instead.".to_owned()
        ),
        "{:?}",
        texts(&rt)
    );
    assert!(rt.find("found-server-0").is_none());
    assert!(names_a_field(&rt, "Server address"));
    tap(&mut rt, "remote-continue");
    assert_eq!(step(&rt), Some(Step::RemoteCode));
    assert_eq!(rt.state.remote_setup.address.text, "studio.local");
}

#[test]
fn pair_pairs_with_the_code_and_says_why_it_could_not() {
    let mut rt = runtime("onboarding-remote-code", true, PANE_SIZE);
    assert!(names_a_field(&rt, "Pairing code"));
    let pair = node(&rt, "remote-pair");
    assert_eq!(pair["role"], "default-button", "Pair is the one Primary");
    tap(&mut rt, "remote-pair");
    assert!(
        texts(&rt).contains(&"Pairing…".to_owned()),
        "{:?}",
        texts(&rt)
    );
    assert_eq!(step(&rt), Some(Step::RemoteCode), "waits for the server");

    let rt = runtime("onboarding-remote-code-failed", true, PANE_SIZE);
    assert!(texts(&rt).contains(&"Couldn't pair".to_owned()));
    assert!(
        texts(&rt)
            .iter()
            .any(|text| text.contains("pairing code is wrong"))
    );
}

#[test]
fn a_pairing_that_answers_after_back_changes_nothing() {
    let mut rt = runtime("onboarding-remote-code", true, PANE_SIZE);
    tap(&mut rt, "remote-pair");
    tap(&mut rt, "remote-back");
    tap(&mut rt, "choose-local-button");
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Local
    );
    rt.update(|ui, _| {
        crate::rune_ui::remote_onboarding::paired(
            ui,
            crate::app_settings::RemoteServer {
                address: "studio.local:7323".into(),
                name: "Studio".into(),
                fingerprint: "00".repeat(32),
            },
        );
    });
    settle(&mut rt);
    assert_eq!(
        rt.state.settings.transcription_mode,
        TranscriptionMode::Local,
        "the late answer can't take the choice back"
    );
    assert!(rt.state.settings.remote_server.is_none());
}

#[test]
fn choosing_my_server_leaves_the_listener_until_pairing() {
    let mut rt = runtime("onboarding-choice", true, PANE_SIZE);
    tap(&mut rt, "choose-remote-button");
    assert!(
        !sent(&rt)
            .iter()
            .any(|request| matches!(request, Request::Desktop(_))),
        "the listener restarted with no server: {:?}",
        sent(&rt)
    );
}

#[test]
fn the_server_downloads_its_model_and_the_tour_moves_on_once_it_is_ready() {
    let mut rt = runtime("onboarding-remote-model", true, PANE_SIZE);
    assert_eq!(step(&rt), Some(Step::RemoteModel));
    assert!(texts(&rt).contains(&"Choose a model for Studio".to_owned()));
    assert!(texts(&rt).contains(&"40%".to_owned()), "{:?}", texts(&rt));
    tap(&mut rt, "server-model-choose-parakeet_v3");
    assert_eq!(
        rt.state.server_models.asked.as_deref(),
        Some("parakeet_v3"),
        "the pick goes to the server"
    );
    assert!(downloads(&rt).is_empty(), "{:?}", sent(&rt));

    let list = rt.state.server_models.list.as_mut().unwrap();
    list.preparing = None;
    list.selected = Some("parakeet_v3".into());
    for model in &mut list.models {
        model.installed = model.id == "parakeet_v3";
    }
    rt.state.server_models.asked = None;
    settle(&mut rt);
    assert!(
        !rt.state.tour.as_ref().unwrap().flow.choosing(),
        "past the Remote steps: {:?}",
        step(&rt)
    );
    assert!(rt.find("first-choice").is_none());
    assert!(
        rt.state.first_run.is_some(),
        "the story's permissions and practice follow"
    );
    assert!(downloads(&rt).is_empty(), "{:?}", sent(&rt));
}

/// The window-wide check (`every_control_in_every_scene_has_a_name`) over
/// these screens alone: a control with no name can't be used with a screen
/// reader.
#[test]
fn every_control_on_these_screens_has_a_name() {
    fn unnamed(node: &serde_json::Value, out: &mut Vec<String>) {
        let role = node["role"].as_str().unwrap_or_default();
        let acts = node["actions"]
            .as_array()
            .is_some_and(|actions| actions.iter().any(|a| a == "click" || a == "focus"));
        let control = matches!(role, "button" | "default-button" | "text-input");
        if (acts || control) && node["name"].as_str().unwrap_or_default().trim().is_empty() {
            out.push(format!("{role} {}", node["key"]));
        }
        for child in node["children"].as_array().into_iter().flatten() {
            unnamed(child, out);
        }
    }
    for scene in SCENES {
        let rt = runtime(scene, true, PANE_SIZE);
        let mut missing = Vec::new();
        unnamed(&rt.accessibility_json(), &mut missing);
        assert!(missing.is_empty(), "{scene}: {missing:?}");
    }
}

#[test]
fn remote_onboarding_goldens() {
    let _goldens = Goldens::collect();
    for scene in SCENES {
        for dark in [true, false] {
            check_golden(scene, dark, PANE_SIZE);
        }
    }
}
