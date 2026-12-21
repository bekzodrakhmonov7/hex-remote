//! Seam 3, Server model management: in Remote mode General's Speech model
//! row and the picker read the paired server's Models, and choosing one asks
//! the server. Nothing here reaches a server or downloads: a fixture records
//! the host requests a window would send, and there must be none.

use super::*;

fn shows(rt: &Runtime<Ui>, text: &str) -> bool {
    texts(rt).iter().any(|shown| shown == text)
}

#[test]
fn the_picker_lists_the_servers_models_labelled_with_its_name() {
    let rt = runtime("server-models", true, PANE_SIZE);
    let dialog = crate::rune_ui::accessibility_tests::node(&rt, "server-models-dialog");
    assert_eq!(dialog["role"], "dialog");
    assert_eq!(dialog["name"], "Models on Studio");
    assert!(shows(&rt, "Used by 2 devices"), "{:?}", texts(&rt));
    let listed = rt.state.server_models.list.as_ref().unwrap();
    for model in &listed.models {
        assert!(
            rt.find(&format!("server-model-{}", model.id)).is_some(),
            "{} has no row",
            model.id
        );
        assert!(shows(&rt, &model.name), "{} isn't shown", model.name);
    }
    // A model the server doesn't offer isn't listed, however the local
    // catalog ranks it.
    assert!(rt.find("server-model-qwen3_asr_0.6b").is_none());
    let done = crate::rune_ui::accessibility_tests::node(&rt, "server-models-done");
    assert_eq!(done["role"], "default-button", "Done is the one Primary");
    let use_parakeet =
        crate::rune_ui::accessibility_tests::node(&rt, "server-model-choose-parakeet_v3");
    assert_eq!(use_parakeet["name"], "Use");
    let download_cohere =
        crate::rune_ui::accessibility_tests::node(&rt, "server-model-choose-cohere_transcribe_2");
    assert_eq!(download_cohere["name"], "Download");
}

#[test]
fn the_servers_download_shows_its_progress_on_the_device() {
    let rt = runtime("server-models", true, PANE_SIZE);
    let row = "server-model-whisper_large_v3_turbo";
    assert!(
        texts_under(&rt, row)
            .iter()
            .any(|text| text == "Downloading"),
        "{:?}",
        texts_under(&rt, row)
    );
    assert!(
        texts_under(&rt, row).iter().any(|text| text == "40%"),
        "{:?}",
        texts_under(&rt, row)
    );
    assert!(
        rt.find("server-model-choose-whisper_large_v3_turbo")
            .is_none(),
        "a model the server is downloading can't be chosen again"
    );
}

#[test]
fn choosing_a_model_asks_the_server_and_never_this_device() {
    let mut rt = runtime("server-models", true, PANE_SIZE);
    tap(&mut rt, "server-model-choose-parakeet_v3");
    assert_eq!(
        rt.state.server_models.asked.as_deref(),
        Some("parakeet_v3"),
        "the choice goes to the server"
    );
    assert!(sent(&rt).is_empty(), "the host was asked: {:?}", sent(&rt));
    assert_eq!(saved(&rt), 0, "the device's own selection stays");
    assert!(rt.state.is_modal(Modal::ServerModels));
    assert!(
        rt.find("server-model-choose-parakeet_v3").is_none(),
        "the row waits on the server"
    );
}

#[test]
fn general_names_the_server_wide_model_and_its_devices() {
    let rt = runtime("server-models-general", true, PANE_SIZE);
    let selected = rt
        .state
        .server_models
        .list
        .as_ref()
        .and_then(crate::remote::ServerModels::selected_model)
        .unwrap()
        .name
        .clone();
    let control = crate::rune_ui::accessibility_tests::node(&rt, "transcription-control");
    assert_eq!(control["name"], "Speech model");
    assert_eq!(control["value"], selected.as_str());
    assert!(
        shows(&rt, "On Studio · Used by 2 devices"),
        "{:?}",
        texts(&rt)
    );
    assert!(
        rt.find("transcription-download").is_none(),
        "Remote mode offers no local download"
    );
}

#[test]
fn generals_speech_model_opens_the_servers_picker_not_the_local_one() {
    let mut rt = runtime("server-models-general", true, PANE_SIZE);
    tap(&mut rt, "transcription-control");
    assert!(rt.state.is_modal(Modal::ServerModels));
    assert!(sent(&rt).is_empty());
}

#[test]
fn one_device_reads_used_by_1_device() {
    let mut rt = runtime("server-models", true, PANE_SIZE);
    rt.state.server_models.list.as_mut().unwrap().devices = 1;
    rt.invalidate();
    settle(&mut rt);
    assert!(shows(&rt, "Used by 1 device"), "{:?}", texts(&rt));
}

#[test]
fn server_models_goldens() {
    let _goldens = Goldens::collect();
    for dark in [true, false] {
        for scene in ["server-models-general", "server-models"] {
            check_golden(scene, dark, PANE_SIZE);
        }
    }
}

#[test]
fn every_way_to_the_picker_opens_the_servers_in_remote_mode() {
    let mut rt = runtime("server-models-general", true, PANE_SIZE);
    // The menu bar's Open models and in-app links open the picker this way.
    crate::rune_ui::picker::open(&mut rt.state);
    assert!(rt.state.is_modal(Modal::ServerModels));
    assert!(!rt.state.is_modal(Modal::Picker));
    assert!(sent(&rt).is_empty());
}
