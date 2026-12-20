//! The Server unreachable prompt: what the dictation shortcut opens in Remote
//! mode while the paired server doesn't answer, so nobody records into
//! nowhere (`GLOSSARY.md`).
//!
//! Retry sends the dictation held in memory again (or, with none held, asks
//! the server how it is); its text lands on the clipboard, since the app it
//! was meant for is no longer in front. Open settings shows General. Use
//! local instead first names what would download and only then switches
//! Transcription to Local and downloads; Cancel downloads nothing. Hex never
//! switches to Local by itself.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

use rune::{El, Tx, col};

use super::controls::{ButtonKind, ModalWidth, Paint, button, modal_panel, modal_sheet, note};
use super::{Destination, Modal, Request, Ui};
use crate::app_settings::TranscriptionMode;
use crate::desktop::host::DesktopAction;
use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::remote::link::{self, Retried};

/// How long the HUD says a retried dictation is on the clipboard.
const COPIED_VISIBLE: Duration = Duration::from_secs(4);

/// Which question the prompt asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    /// Retry, Open settings, or Use local instead.
    #[default]
    Choose,
    /// Use local instead's confirmation, naming the download.
    ConfirmLocal,
}

/// The prompt's state while it is open.
#[derive(Default)]
pub(super) struct Prompt {
    pub(super) step: Step,
    /// A dictation the server didn't take is held in memory for Retry.
    pub(super) holding: bool,
    /// A Retry under way.
    pub(super) retrying: bool,
    answer: Option<Receiver<Retried>>,
    /// Why the last Retry didn't go through.
    pub(super) note: Option<String>,
}

/// Lets a refused dictation shortcut bring the window up; [`poll`] then
/// opens the prompt in it.
pub(super) fn install(window: rune::AppHandle<Ui>) {
    link::set_prompt_opener(move || {
        window.open();
        window.wake();
    });
}

/// Opens the prompt alone, on its first question, reading the link.
/// A press while a Retry is under way leaves the prompt waiting on it.
pub(super) fn open(ui: &mut Ui) {
    if ui.is_modal(Modal::ServerUnreachable) && ui.server_prompt.retrying {
        return;
    }
    ui.open_modal(Modal::ServerUnreachable);
    let live = !ui.is_fixture();
    ui.server_prompt = Prompt {
        holding: live && link::global().holding(),
        ..Prompt::default()
    };
}

fn close(ui: &mut Ui) {
    ui.close_modal_if(Modal::ServerUnreachable);
}

/// Opens the prompt when a dictation shortcut asked for it, and takes
/// Retry's answer. True when the window changed.
pub(super) fn poll(ui: &mut Ui) -> bool {
    let mut changed = false;
    if !ui.is_fixture() && link::global().take_prompt() {
        open(ui);
        changed = true;
    }
    let answer = match ui.server_prompt.answer.as_ref().map(Receiver::try_recv) {
        Some(Ok(answer)) => answer,
        Some(Err(TryRecvError::Disconnected)) => Retried::Failed(tr("Failed").to_owned()),
        Some(Err(TryRecvError::Empty)) | None => return changed,
    };
    ui.server_prompt.answer = None;
    ui.server_prompt.retrying = false;
    match answer {
        Retried::Transcribed(text) => {
            if let Some(window) = &ui.window {
                window.update(move |_, tx| tx.copy(text));
            }
            super::live_text::show_notice(
                tr("Your retried dictation is on the clipboard.").to_owned(),
                COPIED_VISIBLE,
            );
            close(ui);
        }
        Retried::Reachable | Retried::NotPaired => close(ui),
        Retried::Unreachable(_) => {
            ui.server_prompt.note =
                Some(tr("Still unreachable. Check the server and try again.").to_owned());
        }
        Retried::Failed(reason) => ui.server_prompt.note = Some(reason),
    }
    true
}

/// Retry: off the window's thread, since it waits on the server. A fixture
/// only shows it under way.
fn retry(ui: &mut Ui) {
    if ui.server_prompt.retrying {
        return;
    }
    ui.server_prompt.retrying = true;
    ui.server_prompt.note = None;
    if ui.is_fixture() {
        return;
    }
    let (sender, answer) = sync_channel(1);
    let waker = ui.modes.waker.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-remote-retry".into())
        .spawn(move || {
            let _ = sender.send(link::global().retry());
            if let Some(wake) = waker {
                wake();
            }
        });
    if spawned.is_err() {
        ui.server_prompt.retrying = false;
        ui.server_prompt.note = Some(tr("Failed").to_owned());
        return;
    }
    ui.server_prompt.answer = Some(answer);
}

fn open_settings(ui: &mut Ui, tx: &mut Tx) {
    close(ui);
    super::show(ui, Destination::Settings, tx);
}

/// What Use local instead would download: the selected model, unless it is
/// already here, and in a live window the speech detector when missing.
fn local_download_bytes(ui: &Ui) -> u64 {
    let selection = &ui.settings.transcription;
    // A fixture that names no installed models has none, so its size never
    // depends on this computer's models folder.
    let knows_installed = !ui.is_fixture() || ui.picker.installed.is_some();
    let installed = |model: &crate::transcription::models::ModelDefinition| {
        knows_installed && ui.picker.installed(model, &selection.language)
    };
    let model = crate::transcription::models::validate(selection)
        .ok()
        .filter(|model| !installed(model))
        .and_then(|model| model.download_bytes())
        .unwrap_or(0);
    let detector = if ui.is_fixture() || crate::transcription::models::speech_detector_installed() {
        0
    } else {
        crate::transcription::models::SPEECH_DETECTOR_ARTIFACT.bytes
    };
    model + detector
}

/// Confirmed: Transcription becomes Local, and only now the selected model
/// downloads. The listener restarts on it once it is ready. False when the
/// settings didn't save, so nothing downloads.
pub(super) fn switch_to_local(ui: &mut Ui) -> bool {
    if !ui.update(|settings| settings.transcription_mode = TranscriptionMode::Local) {
        return false;
    }
    let selection = ui.settings.transcription.clone();
    ui.send(Request::Desktop(DesktopAction::StopListening));
    ui.send(Request::ChooseModel {
        model: selection.model,
        language: selection.language,
    });
    ui.send(Request::Desktop(DesktopAction::StartListening));
    true
}

fn use_local(ui: &mut Ui, tx: &mut Tx) {
    if switch_to_local(ui) {
        open_settings(ui, tx);
    }
}

fn model_name(ui: &Ui) -> String {
    crate::transcription::models::validate(&ui.settings.transcription)
        .map(|model| model.name.to_string())
        .unwrap_or_else(|_| ui.settings.transcription.model.as_str().to_owned())
}

/// The scrim and the prompt's panel.
pub(super) fn modal(ui: &Ui, p: Paint) -> [El; 2] {
    let panel = match ui.server_prompt.step {
        Step::Choose => choose(ui, p),
        Step::ConfirmLocal => confirm_local(ui, p),
    };
    modal_sheet(p, "server-unreachable", panel, close)
}

fn choose(ui: &Ui, p: Paint) -> El {
    let prompt = &ui.server_prompt;
    let server = ui
        .settings
        .remote_server
        .as_ref()
        .map(|server| server.name.as_str())
        .unwrap_or_default();
    let mut body = col().key("server-unreachable-body").child(note(
        "server-unreachable-reason",
        &tr_fill(
            "Hex can't reach {}. Check that the server is on and running hex serve, then retry.",
            server,
        ),
        p.text(),
    ));
    if prompt.holding {
        body = body.child(note(
            "server-unreachable-held",
            tr("Your last dictation is held in memory until you retry. Hex never saves it to disk."),
            p.muted(),
        ));
    }
    if let Some(reason) = &prompt.note {
        body = body.child(note("server-unreachable-note", reason, p.danger()));
    }
    let retry_label = if prompt.retrying {
        tr("Checking…")
    } else {
        tr("Retry")
    };
    modal_panel(
        p,
        "server-unreachable-dialog",
        tr("Server unreachable"),
        ModalWidth::Narrow,
        vec![body],
        vec![
            button(
                p,
                "server-unreachable-use-local",
                tr("Use local instead"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| {
                    ui.server_prompt.step = Step::ConfirmLocal;
                    ui.server_prompt.note = None;
                },
            ),
            button(
                p,
                "server-unreachable-settings",
                tr("Open settings"),
                ButtonKind::Secondary,
                open_settings,
            ),
            button(
                p,
                "server-unreachable-retry",
                retry_label,
                ButtonKind::Primary,
                |ui: &mut Ui, _| retry(ui),
            )
            .default_button(),
        ],
    )
}

/// Switching to Local's confirmation: what downloads, with its size, and
/// the confirm button's label, which names the size too.
pub(super) fn local_confirmation(ui: &Ui) -> (String, String) {
    let bytes = local_download_bytes(ui);
    let model = model_name(ui);
    if bytes > 0 {
        let size = super::picker::bytes_label(bytes);
        (
            tr_named(
                "Hex will download {model} ({size}) to this device and transcribe here instead of on your server.",
                &[("model", &model), ("size", &size)],
            ),
            tr_fill("Download {}", &size),
        )
    } else {
        (
            tr_fill(
                "{} is already on this device. Hex will transcribe here instead of on your server.",
                &model,
            ),
            tr("Use local").to_owned(),
        )
    }
}

fn confirm_local(ui: &Ui, p: Paint) -> El {
    let (copy, confirm) = local_confirmation(ui);
    modal_panel(
        p,
        "server-unreachable-dialog",
        tr("Use local transcription?"),
        ModalWidth::Narrow,
        vec![note("server-unreachable-download", &copy, p.text())],
        vec![
            button(
                p,
                "server-unreachable-cancel",
                tr("Cancel"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.server_prompt.step = Step::Choose,
            ),
            button(
                p,
                "server-unreachable-confirm-local",
                &confirm,
                ButtonKind::Primary,
                use_local,
            )
            .default_button(),
        ],
    )
}

/// A fixture of the prompt in Remote mode, paired with "Studio", on `step`.
pub(super) fn fixture(ui: &mut Ui, step: Step, holding: bool) {
    ui.settings.transcription_mode = TranscriptionMode::Remote;
    ui.settings.remote_server = Some(crate::app_settings::RemoteServer {
        address: "studio.local:7323".into(),
        name: "Studio".into(),
        fingerprint: "00".repeat(32),
    });
    ui.open_modal(Modal::ServerUnreachable);
    ui.server_prompt = Prompt {
        step,
        holding,
        ..Prompt::default()
    };
}
