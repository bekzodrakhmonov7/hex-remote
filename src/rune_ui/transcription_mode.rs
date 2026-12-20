//! Settings › General's Transcription row: "On this device" or "On my
//! server", the same choice as the first launch's (`GLOSSARY.md`).
//!
//! On my server switches at once when a Remote server is paired, and
//! otherwise pairs first in a sheet, through the first launch's Pairing.
//! On this device first names what would download, with its size, as Use
//! local instead does; only confirming switches and downloads. Switching to
//! Remote keeps the local Models: in Remote mode Delete local models moves
//! them to the Trash, and Forget this server ends the Pairing on this
//! device. Both ask once more before they act.

use rune::{El, TextEdit, Tx, row, text};
use rune_kit::TextInput;

use super::controls::{
    ButtonKind, CardRow, METRICS, ModalWidth, Paint, button, button_enabled, icon_described_row,
    modal_panel, modal_sheet, note,
};
use super::general::pick_select;
use super::icons::{GLOBE, TERMINAL};
use super::lists::{Tone, error_panel, row_button};
use super::remote_onboarding::{SERVE_COMMAND, restart_listener, save_pairing};
use super::{Modal, Ui, picker, remote_onboarding, server_unreachable};
use crate::app_settings::{RemoteServer, TranscriptionMode};
use crate::desktop::i18n::{tr, tr_fill};

const MODES: [TranscriptionMode; 2] = [TranscriptionMode::Local, TranscriptionMode::Remote];

/// What the Transcription sheet asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sheet {
    /// On my server with no server paired: the address and pairing code.
    Pair,
    /// On this device: what downloads, with its size.
    ConfirmLocal,
}

/// A row's action that asks once more before it acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Armed {
    Forget,
    DeleteLocalModels,
}

/// The rows' own state.
#[derive(Default)]
pub(super) struct RowActions {
    pub(super) armed: Option<Armed>,
    /// The action that last failed, and why.
    pub(super) error: Option<(Armed, String)>,
}

/// Whether Settings' Pair sheet is open, so Pairing's answer is its own.
pub(super) fn pairing(ui: &Ui) -> bool {
    ui.is_modal(Modal::Transcription(Sheet::Pair))
}

/// Pairing from the sheet succeeded: this device transcribes on the server
/// from now on, and the sheet closes.
pub(super) fn paired(ui: &mut Ui, server: RemoteServer) {
    if save_pairing(ui, server) {
        ui.close_modal_if(Modal::Transcription(Sheet::Pair));
    }
}

/// The sheet closed: a Pairing still under way is dropped, so its answer
/// never switches Transcription after the person cancelled.
pub(super) fn on_close(ui: &mut Ui) {
    ui.remote_setup.cancel_pairing();
}

fn close(ui: &mut Ui) {
    if let Some(Modal::Transcription(sheet)) = ui.modal {
        ui.close_modal_if(Modal::Transcription(sheet));
    }
}

/// The person picked `mode` in the row.
fn choose(ui: &mut Ui, mode: TranscriptionMode) {
    ui.remote_setup.row = RowActions::default();
    if ui.settings.transcription_mode == mode {
        return;
    }
    match mode {
        TranscriptionMode::Local => ui.open_modal(Modal::Transcription(Sheet::ConfirmLocal)),
        TranscriptionMode::Remote if ui.settings.remote_server.is_some() => {
            if ui.update(|settings| settings.transcription_mode = TranscriptionMode::Remote) {
                restart_listener(ui);
            }
        }
        TranscriptionMode::Remote => open_pairing(ui),
    }
}

fn open_pairing(ui: &mut Ui) {
    ui.remote_setup.cancel_pairing();
    ui.remote_setup.address = TextEdit::new(String::new());
    ui.remote_setup.code = TextEdit::new(String::new());
    ui.open_modal(Modal::Transcription(Sheet::Pair));
}

/// Whether both the server's address and its pairing code are entered.
fn entered(ui: &Ui) -> bool {
    let setup = &ui.remote_setup;
    !setup.address.text.trim().is_empty() && !setup.code.text.trim().is_empty()
}

fn pair(ui: &mut Ui, _: &mut Tx) {
    if entered(ui) {
        remote_onboarding::pair(ui);
    }
}

fn confirm_local(ui: &mut Ui, _: &mut Tx) {
    if server_unreachable::switch_to_local(ui) {
        close(ui);
    }
}

/// Asks once more, or acts when the same action is already armed.
fn press(ui: &mut Ui, action: Armed) {
    ui.remote_setup.row.error = None;
    if ui.remote_setup.row.armed != Some(action) {
        ui.remote_setup.row.armed = Some(action);
        return;
    }
    ui.remote_setup.row.armed = None;
    let done = match action {
        Armed::Forget => forget(ui),
        Armed::DeleteLocalModels => delete_local_models(ui),
    };
    if let Err(error) = done {
        ui.remote_setup.row.error = Some((action, error));
    }
}

/// Forget this server: settings drop the server and then the device key
/// goes, so a failed save leaves the Pairing whole. A fixture keeps this
/// computer's key and only saves. The listener restarts to read "No server
/// paired" in Remote mode.
fn forget(ui: &mut Ui) -> Result<(), String> {
    let before = ui.settings.clone();
    let live = !ui.is_fixture();
    let mut save = |_: &crate::app_settings::AppSettings| {
        if ui.update(|settings| settings.remote_server = None) {
            Ok(())
        } else {
            Err(color_eyre::eyre::eyre!(ui.error.take().unwrap_or_default()))
        }
    };
    let forgot = if live {
        crate::remote::forget_this_device(&before, save)
    } else {
        save(&before)
    };
    forgot.map_err(|error| format!("{error:#}"))?;
    if ui.settings.transcription_mode == TranscriptionMode::Remote {
        restart_listener(ui);
    }
    Ok(())
}

/// Delete local models. A fixture forgets its installed stand-ins.
fn delete_local_models(ui: &mut Ui) -> Result<(), String> {
    if ui.is_fixture() {
        ui.picker.installed = Some(Vec::new());
        return Ok(());
    }
    crate::transcription::local_models::delete_all().map_err(|error| format!("{error:#}"))
}

/// The bytes local Models take here. A fixture counts its installed
/// stand-ins, so it never reads this computer's models folder.
fn local_bytes(ui: &Ui) -> u64 {
    if !ui.is_fixture() {
        return crate::transcription::local_models::downloaded_bytes();
    }
    ui.picker
        .installed
        .iter()
        .flatten()
        .filter_map(|id| crate::transcription::models::definition(*id).download_bytes())
        .sum()
}

/// The Transcription row, then the paired server's and the local Models'
/// rows where they apply.
pub(super) fn rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let mode = ui.settings.transcription_mode;
    let remote = mode == TranscriptionMode::Remote;
    let selected = MODES.iter().position(|each| *each == mode).unwrap_or(0);
    // Local reads as it always has, in one line; Remote says where it goes.
    let description = remote.then(|| {
        let copy =
            tr("A computer you own runs Hex and transcribes for this one. Nothing downloads here.");
        (copy.to_owned(), p.muted())
    });
    let mut rows: Vec<CardRow> = vec![
        icon_described_row(
            p,
            "transcription-mode",
            &GLOBE,
            tr("Transcription"),
            description,
            pick_select(
                ui,
                p,
                "transcription-mode-select",
                tr("Transcription"),
                vec![tr("On this device"), tr("On my server")],
                selected,
                |ui: &mut Ui, index| choose(ui, MODES[index]),
                layer,
            ),
        )
        .into(),
    ];
    if let Some(row) = server_row(ui, p, remote) {
        rows.push(row.into());
    }
    if let Some(bytes) = local_models(ui) {
        rows.push(local_models_row(ui, p, bytes).into());
    }
    rows
}

/// Whether the Paired server row shows: with a server paired, or in Remote
/// mode to pair one.
pub(super) fn shows_server(ui: &Ui) -> bool {
    ui.settings.remote_server.is_some()
        || ui.settings.transcription_mode == TranscriptionMode::Remote
}

/// The bytes local Models take, while the Local models row shows them: in
/// Remote mode only, so Local never reads the models folder for it.
pub(super) fn local_models(ui: &Ui) -> Option<u64> {
    (ui.settings.transcription_mode == TranscriptionMode::Remote)
        .then(|| local_bytes(ui))
        .filter(|bytes| *bytes > 0)
}

/// The row's description, or why its action last failed.
fn said(ui: &Ui, p: Paint, action: Armed, copy: String) -> Option<(String, rune::Color)> {
    Some(match &ui.remote_setup.row.error {
        Some((failed, error)) if *failed == action => (error.clone(), p.danger()),
        _ => (copy, p.muted()),
    })
}

/// The paired server with Forget this server; in Remote mode with none
/// paired, Pair.
fn server_row(ui: &Ui, p: Paint, remote: bool) -> Option<El> {
    let Some(server) = &ui.settings.remote_server else {
        return remote.then(|| {
            icon_described_row(
                p,
                "transcription-server",
                &TERMINAL,
                tr("Paired server"),
                Some((tr("No server paired").to_owned(), p.muted())),
                row_button(
                    p,
                    "transcription-pair",
                    tr("Pair"),
                    ButtonKind::Secondary,
                    |ui: &mut Ui, _| open_pairing(ui),
                ),
            )
        });
    };
    Some(icon_described_row(
        p,
        "transcription-server",
        &TERMINAL,
        tr("Paired server"),
        said(
            ui,
            p,
            Armed::Forget,
            format!("{} · {}", server.name, server.address),
        ),
        armed_control(
            ui,
            p,
            Armed::Forget,
            ("transcription-forget", tr("Forget this server")),
            tr("Forget"),
        ),
    ))
}

fn local_models_row(ui: &Ui, p: Paint, bytes: u64) -> El {
    icon_described_row(
        p,
        "transcription-local-models",
        &rune_theme_opencode::icons::TRASH,
        tr("Local models"),
        said(
            ui,
            p,
            Armed::DeleteLocalModels,
            tr_fill("{} on this device", &picker::bytes_label(bytes)),
        ),
        armed_control(
            ui,
            p,
            Armed::DeleteLocalModels,
            ("transcription-delete-local", tr("Delete local models")),
            tr("Delete"),
        ),
    )
}

/// The action's button, or once pressed, Cancel and its Danger confirm.
fn armed_control(
    ui: &Ui,
    p: Paint,
    action: Armed,
    (key, label): (&str, &str),
    confirm: &str,
) -> El {
    let act = move |ui: &mut Ui, _: &mut Tx| press(ui, action);
    if ui.remote_setup.row.armed != Some(action) {
        return row_button(p, key, label, ButtonKind::Secondary, act);
    }
    row()
        .key(format!("{key}-asking"))
        .gap(8.0)
        .center_y()
        .child(row_button(
            p,
            &format!("{key}-cancel"),
            tr("Cancel"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| ui.remote_setup.row.armed = None,
        ))
        .child(row_button(
            p,
            &format!("{key}-confirm"),
            confirm,
            ButtonKind::Danger,
            act,
        ))
}

/// The scrim and the sheet's panel.
pub(super) fn modal(ui: &Ui, p: Paint, sheet: Sheet) -> [El; 2] {
    let panel = match sheet {
        Sheet::Pair => pair_panel(ui, p),
        Sheet::ConfirmLocal => confirm_local_panel(ui, p),
    };
    modal_sheet(p, "transcription", panel, close)
}

fn cancel(p: Paint) -> El {
    button(
        p,
        "transcription-cancel",
        tr("Cancel"),
        ButtonKind::Secondary,
        |ui: &mut Ui, _| close(ui),
    )
}

/// On this device: what downloads, with its size, before anything does.
fn confirm_local_panel(ui: &Ui, p: Paint) -> El {
    let (copy, confirm) = server_unreachable::local_confirmation(ui);
    modal_panel(
        p,
        "transcription-dialog",
        tr("Use local transcription?"),
        ModalWidth::Narrow,
        vec![note("transcription-local-download", &copy, p.text())],
        vec![
            cancel(p),
            button(
                p,
                "transcription-confirm-local",
                &confirm,
                ButtonKind::Primary,
                confirm_local,
            )
            .default_button(),
        ],
    )
}

/// On my server with none paired: `hex serve`, its address, and its code.
fn pair_panel(ui: &Ui, p: Paint) -> El {
    let setup = &ui.remote_setup;
    let pairing = setup.pairing();
    let mut body = vec![
        note(
            "transcription-pair-guide",
            tr(
                "On the computer that will transcribe, install Hex, then run this command. It shows the server's address and a pairing code.",
            ),
            p.muted(),
        ),
        text(SERVE_COMMAND)
            .key("transcription-serve-command")
            .font(p.k.ty.mono)
            .color(p.text()),
        TextInput::new(&setup.address)
            .placeholder("studio.local")
            .label(tr("Server address"))
            .width(Some(METRICS.reading_w))
            .on_edit(|ui: &mut Ui| &mut ui.remote_setup.address)
            .on_submit(pair)
            .build(p.k)
            .key("transcription-server-address"),
        super::server_discovery::list(ui, p, "transcription-found-servers", |_| {}),
        TextInput::new(&setup.code)
            .placeholder("123 456")
            .label(tr("Pairing code"))
            .width(Some(METRICS.reading_w))
            .invalid(setup.error.is_some())
            .on_edit(|ui: &mut Ui| &mut ui.remote_setup.code)
            .on_submit(pair)
            .build(p.k)
            .key("transcription-pairing-code"),
    ];
    if let Some(error) = &setup.error {
        body.push(error_panel(
            p,
            "transcription-pairing-error",
            tr("Couldn't pair"),
            error,
            Tone::Danger,
        ));
    }
    let label = if pairing {
        tr("Pairing…")
    } else {
        tr("Pair")
    };
    modal_panel(
        p,
        "transcription-dialog",
        tr("Pair with your server"),
        ModalWidth::Narrow,
        body,
        vec![
            cancel(p),
            button_enabled(
                p,
                "transcription-pair-confirm",
                label,
                ButtonKind::Primary,
                entered(ui) && !pairing,
                pair,
            )
            .default_button(),
        ],
    )
}

/// A fixture of General in `mode` with "Studio" paired and Parakeet V3
/// downloaded here.
pub(super) fn fixture(ui: &mut Ui, mode: TranscriptionMode) {
    use crate::transcription::models::TranscriptionModelId;
    ui.settings.transcription_mode = mode;
    ui.settings.remote_server = Some(RemoteServer {
        address: "studio.local:7323".into(),
        name: "Studio".into(),
        fingerprint: "00".repeat(32),
    });
    ui.picker.installed = Some(vec![TranscriptionModelId::ParakeetV3]);
}

/// A fixture of On this device picked in Remote mode: the confirmation.
pub(super) fn fixture_confirm_local(ui: &mut Ui) {
    choose(ui, TranscriptionMode::Local);
}

/// A fixture of On my server picked with no server paired: the Pair sheet,
/// Studio found on the local network, address and code typed.
pub(super) fn fixture_pairing(ui: &mut Ui) {
    ui.settings.transcription_mode = TranscriptionMode::Local;
    ui.settings.remote_server = None;
    ui.picker.installed = Some(Vec::new());
    choose(ui, TranscriptionMode::Remote);
    super::server_discovery::fixture(ui, Some(vec![super::server_discovery::studio()]));
    ui.remote_setup.address = TextEdit::new("studio.local".to_owned());
    ui.remote_setup.code = TextEdit::new("482 913".to_owned());
}
