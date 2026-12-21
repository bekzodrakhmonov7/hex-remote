//! Remote mode's speech model: General's row and the picker, both fed the
//! paired Remote server's Models rather than this device's catalog
//! (`GLOSSARY.md`). Choosing one asks the server to download and switch to
//! it, as the Server-wide model of every Paired device; nothing goes to this
//! device's preparation worker and nothing downloads here. While the server
//! downloads, the picker asks it again every [`FOLLOW_EVERY`] to show the
//! progress.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

use rune::{El, row, text};

use super::controls::{
    ButtonKind, CardRow, ModalWidth, Paint, button, card, described_row, icon_described_row,
    modal_header, modal_panel_under, modal_scroll_body, modal_sheet, note, value_button,
};
use super::icons::WAVE;
use super::lists::{Tone, error_panel, row_button};
use super::{Modal, Ui};
use crate::app_settings::TranscriptionMode;
use crate::desktop::i18n::{tr, tr_fill};
use crate::remote::{ServerModel, ServerModels, Stage};

/// How often the open picker asks the server how its download goes.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);

/// What the picker knows of the server's Models.
#[derive(Default)]
pub(super) struct ServerPicker {
    /// The server's last answer; General's row shows its Server-wide model.
    pub(super) list: Option<ServerModels>,
    /// Why the last request didn't go through.
    pub(super) error: Option<String>,
    /// The Model this device asked the server for, until it answers.
    pub(super) asked: Option<String>,
    /// The request under way.
    answer: Option<Receiver<Result<ServerModels, String>>>,
    /// The certificate fingerprint of the server last asked, so a newly
    /// paired server is asked again.
    listed_for: Option<String>,
}

/// Whether the device's model choices go to its Remote server.
pub(super) fn remote(ui: &Ui) -> bool {
    ui.settings.transcription_mode == TranscriptionMode::Remote
}

fn server_name(ui: &Ui) -> &str {
    ui.settings
        .remote_server
        .as_ref()
        .map(|server| server.name.as_str())
        .unwrap_or_default()
}

/// Opens the picker and asks the server for its Models.
pub(super) fn open(ui: &mut Ui) {
    ui.open_modal(Modal::ServerModels);
    ui.server_models.error = None;
    request(ui, Duration::ZERO, None);
}

fn close(ui: &mut Ui) {
    ui.close_modal_if(Modal::ServerModels);
}

/// Asks the server for its list after `after`, or to choose `model`, off the
/// window's thread. A fixture asks nothing.
fn request(ui: &mut Ui, after: Duration, model: Option<String>) {
    ui.server_models.listed_for = fingerprint(ui);
    if ui.is_fixture() || (model.is_none() && ui.server_models.answer.is_some()) {
        return;
    }
    let server = ui.settings.remote_server.clone();
    let waker = ui.modes.waker.clone();
    let (sender, answer) = sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("hex-server-models".into())
        .spawn(move || {
            std::thread::sleep(after);
            let result = crate::remote::connection(server.as_ref())
                .map_err(|error| format!("{error:#}"))
                .and_then(|connection| {
                    match &model {
                        Some(model) => connection.choose_model(model),
                        None => connection.models(),
                    }
                    .map_err(|refused| refused.to_string())
                });
            let _ = sender.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });
    match spawned {
        Ok(_) => ui.server_models.answer = Some(answer),
        Err(error) => ui.server_models.error = Some(error.to_string()),
    }
}

fn fingerprint(ui: &Ui) -> Option<String> {
    ui.settings
        .remote_server
        .as_ref()
        .map(|server| server.fingerprint.clone())
}

/// Asks the server for its Models again, after a request that failed.
pub(super) fn refresh(ui: &mut Ui) {
    ui.server_models.error = None;
    request(ui, Duration::ZERO, None);
}

/// Whether the paired server has a Model ready: its Server-wide model is on
/// the server and no change is under way.
pub(super) fn ready(ui: &Ui) -> bool {
    ui.server_models.list.as_ref().is_some_and(|list| {
        list.preparing.is_none() && list.selected_model().is_some_and(|model| model.installed)
    })
}

/// Asks the server to make `model` the Server-wide model.
fn choose(ui: &mut Ui, model: String) {
    ui.server_models.error = None;
    ui.server_models.asked = Some(model.clone());
    request(ui, Duration::ZERO, Some(model));
}

/// Takes the server's answer, and keeps asking while it downloads and the
/// picker is open, through a failed request too. A live window in Remote
/// mode asks each paired server once for General's row. True when the
/// window changed.
pub(super) fn poll(ui: &mut Ui) -> bool {
    if remote(ui) && ui.live() && ui.server_models.listed_for != fingerprint(ui) {
        request(ui, Duration::ZERO, None);
    }
    let answer = match ui.server_models.answer.as_ref().map(Receiver::try_recv) {
        Some(Ok(answer)) => answer,
        Some(Err(TryRecvError::Disconnected)) => Err(tr("Failed").to_owned()),
        Some(Err(TryRecvError::Empty)) | None => return false,
    };
    let picker = &mut ui.server_models;
    picker.answer = None;
    picker.asked = None;
    match answer {
        Ok(list) => {
            picker.error = None;
            picker.list = Some(list);
        }
        Err(error) => picker.error = Some(error),
    }
    let following = picker
        .list
        .as_ref()
        .is_some_and(|list| list.preparing.is_some());
    let watching =
        ui.is_modal(Modal::ServerModels) || super::remote_onboarding::picking_server_model(ui);
    if following && watching {
        request(ui, FOLLOW_EVERY, None);
    }
    true
}

/// "Used by 2 devices".
fn used_by(devices: usize) -> String {
    if devices == 1 {
        tr("Used by 1 device").to_owned()
    } else {
        tr_fill("Used by {} devices", &devices.to_string())
    }
}

/// General's basics `rows` ending with the Speech model row in Remote mode.
pub(super) fn with_general_row(ui: &Ui, p: Paint, mut rows: Vec<CardRow>) -> Vec<CardRow> {
    rows.push(general_row(ui, p).into());
    rows
}

/// General's Speech model row in Remote mode: the Server-wide model, the
/// server it runs on, and how many devices share it.
fn general_row(ui: &Ui, p: Paint) -> El {
    let server = server_name(ui);
    let list = ui.server_models.list.as_ref();
    let label = list
        .and_then(ServerModels::selected_model)
        .map_or(server, |model| model.name.as_str());
    let mut description = tr_fill("On {}", server);
    if let Some(list) = list {
        description = format!("{description} · {}", used_by(list.devices));
    }
    icon_described_row(
        p,
        "transcription",
        &WAVE,
        tr("Speech model"),
        Some((description, p.muted())),
        value_button(
            p,
            "transcription-control",
            tr("Speech model"),
            label,
            &rune_theme_opencode::icons::CHEVRON_RIGHT,
            open,
        ),
    )
}

/// The scrim and the picker's panel.
pub(super) fn modal(ui: &Ui, p: Paint) -> [El; 2] {
    modal_sheet(p, "server-models", panel(ui, p), close)
}

fn panel(ui: &Ui, p: Paint) -> El {
    let picker = &ui.server_models;
    let title = tr_fill("Models on {}", server_name(ui));
    let devices = picker.list.as_ref().map(|list| {
        text(used_by(list.devices))
            .key("server-models-devices")
            .font(p.description())
            .color(p.muted())
    });
    let mut body = Vec::new();
    if let Some(error) = &picker.error {
        body.push(error_panel(
            p,
            "server-models-error",
            tr("Couldn't load the server's models"),
            error,
            Tone::Danger,
        ));
    }
    if let Some(list) = &picker.list {
        body.push(note(
            "server-models-shared",
            tr("Changing the model changes it for every device that uses this server."),
            p.muted(),
        ));
        if let Some(error) = &list.error {
            body.push(error_panel(
                p,
                "server-models-failed",
                tr("Failed"),
                error,
                Tone::Danger,
            ));
        }
        body.push(modal_scroll_body(
            p,
            "server-models-body",
            vec![card(p, "server-models-list", rows(ui, p, list))],
        ));
    }
    modal_panel_under(
        p,
        "server-models-dialog",
        &title,
        modal_header(p, &title, devices),
        ModalWidth::Medium,
        body,
        vec![
            button(
                p,
                "server-models-done",
                tr("Done"),
                ButtonKind::Primary,
                |ui: &mut Ui, _| close(ui),
            )
            .default_button(),
        ],
    )
}

/// The server's Models, one row each, for the picker and the first run.
pub(super) fn rows(ui: &Ui, p: Paint, list: &ServerModels) -> Vec<El> {
    list.models
        .iter()
        .map(|model| model_row(ui, p, list, model))
        .collect()
}

/// One Model: In use, its download on the server, or Use / Download.
fn model_row(ui: &Ui, p: Paint, list: &ServerModels, model: &ServerModel) -> El {
    let key = format!("server-model-{}", model.id);
    let preparing = list
        .preparing
        .as_ref()
        .filter(|preparing| preparing.model == model.id);
    let description = if let Some(preparing) = preparing {
        Some(match preparing.stage {
            Stage::Downloading => tr("Downloading").to_owned(),
            Stage::Verifying => tr("Verifying model").to_owned(),
            Stage::Loading => tr("Loading model").to_owned(),
        })
    } else if model.installed {
        Some(tr("Downloaded").to_owned())
    } else {
        model.bytes.map(super::picker::bytes_label)
    };
    let asked = ui.server_models.asked.as_deref() == Some(model.id.as_str());
    let control = if let Some(preparing) = preparing {
        progress(p, &model.name, preparing.fraction())
    } else if asked {
        progress(p, &model.name, None)
    } else if list.selected.as_deref() == Some(model.id.as_str()) {
        super::picker::in_use(p)
    } else {
        let id = model.id.clone();
        let label = if model.installed {
            tr("Use")
        } else {
            tr("Download")
        };
        row_button(
            p,
            &format!("server-model-choose-{}", model.id),
            label,
            ButtonKind::Secondary,
            move |ui: &mut Ui, _| choose(ui, id.clone()),
        )
    };
    described_row(
        p,
        &key,
        &model.name,
        description.map(|copy| (copy, p.muted())),
        control,
    )
}

/// The server's download of `name`, named for assistive technology.
fn progress(p: Paint, name: &str, fraction: Option<f32>) -> El {
    let bar = rune_kit::Progress::new(fraction);
    let bar = if fraction.is_some() {
        bar.show_value()
    } else {
        bar
    };
    row()
        .key("server-model-progress")
        .child(bar.build(p.k).w(120.0).label(name))
}

/// A fixture of Remote mode paired with "Studio", whose server shares its
/// model with two devices and downloads Whisper turbo.
pub(super) fn fixture(ui: &mut Ui, open: bool) {
    use crate::transcription::models::TranscriptionModelId;
    let mut list = fixture_list(ui, 2);
    list.selected = Some(
        TranscriptionModelId::ParakeetUnifiedEnglish
            .as_str()
            .to_owned(),
    );
    list.models[0].installed = true;
    list.models[3].installed = true;
    ui.server_models = ServerPicker {
        list: Some(list),
        listed_for: fingerprint(ui),
        ..ServerPicker::default()
    };
    if open {
        ui.open_modal(Modal::ServerModels);
    }
}

/// A fixture of a newly paired "Studio" with no Model yet, downloading
/// Whisper turbo for its first device.
pub(super) fn fixture_without_model(ui: &mut Ui) {
    let list = fixture_list(ui, 1);
    ui.server_models = ServerPicker {
        list: Some(list),
        listed_for: fingerprint(ui),
        ..ServerPicker::default()
    };
}

/// Remote mode paired with "Studio", which lists four Models, none on it,
/// and downloads Whisper turbo.
fn fixture_list(ui: &mut Ui, devices: usize) -> ServerModels {
    use crate::transcription::models::{TranscriptionModelId, definition};
    ui.settings.transcription_mode = TranscriptionMode::Remote;
    ui.settings.remote_server = Some(crate::app_settings::RemoteServer {
        address: "studio.local:7323".into(),
        name: "Studio".into(),
        fingerprint: "00".repeat(32),
    });
    let entry = |id: TranscriptionModelId| {
        let model = definition(id);
        ServerModel {
            id: id.as_str().to_owned(),
            name: model.name.to_string(),
            bytes: model.download_bytes(),
            installed: false,
        }
    };
    let whisper = entry(TranscriptionModelId::WhisperLargeV3Turbo);
    let preparing = crate::remote::Preparing {
        model: whisper.id.clone(),
        stage: Stage::Downloading,
        downloaded_bytes: whisper.bytes.unwrap_or_default() * 2 / 5,
        total_bytes: whisper.bytes,
    };
    ServerModels {
        name: "Studio".into(),
        devices,
        selected: None,
        language: "en".into(),
        models: vec![
            entry(TranscriptionModelId::ParakeetUnifiedEnglish),
            entry(TranscriptionModelId::CohereTranscribe2),
            whisper,
            entry(TranscriptionModelId::ParakeetV3),
        ],
        preparing: Some(preparing),
        error: None,
    }
}
