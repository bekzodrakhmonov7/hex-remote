//! Remote mode's fixtures: the listener reporting Server unreachable, the
//! prompt the dictation shortcut opens then, the server's Models, and the
//! first launch's choice of Transcription mode with its Remote steps.

use super::super::server_unreachable::{self, Step};
use super::super::{Pane, Ui};
use super::super::{remote_onboarding, server_models, transcription_mode};
use super::portal_fixture;
use crate::app_settings::TranscriptionMode;
use crate::desktop::host::ListenerStatus;
use crate::desktop::onboarding::Step as TourStep;

/// General with the listener on and the paired server not answering.
pub(in crate::rune_ui) fn status(ui: &mut Ui) {
    *ui = portal_fixture();
    ui.pane = Pane::General;
    if let Some(view) = &mut ui.view {
        view.listener.status = ListenerStatus::ServerUnreachable;
    }
}

/// The prompt, holding the dictation whose upload failed.
pub(in crate::rune_ui) fn prompt(ui: &mut Ui) {
    status(ui);
    server_unreachable::fixture(ui, Step::Choose, true);
}

/// Use local instead's confirmation, with the selected model not yet here.
pub(in crate::rune_ui) fn confirm_local(ui: &mut Ui) {
    status(ui);
    ui.picker.installed = Some(Vec::new());
    server_unreachable::fixture(ui, Step::ConfirmLocal, true);
}

/// General in Remote mode: the Speech model row names the Server-wide model.
pub(in crate::rune_ui) fn models_row(ui: &mut Ui) {
    *ui = portal_fixture();
    ui.pane = Pane::General;
    server_models::fixture(ui, false);
}

/// The picker fed the server's Models while the server downloads one.
pub(in crate::rune_ui) fn models_picker(ui: &mut Ui) {
    models_row(ui);
    server_models::fixture(ui, true);
}

/// General in Remote mode, Studio paired and a Model still on this device:
/// the Transcription row with Forget this server and Delete local models.
pub(in crate::rune_ui) fn transcription_remote(ui: &mut Ui) {
    models_row(ui);
    transcription_mode::fixture(ui, TranscriptionMode::Remote);
}

/// On my server picked in Settings with no server paired: the Pair sheet.
pub(in crate::rune_ui) fn transcription_pair(ui: &mut Ui) {
    *ui = portal_fixture();
    ui.pane = Pane::General;
    transcription_mode::fixture_pairing(ui);
}

/// On this device picked in Remote mode: the confirmation naming the size.
pub(in crate::rune_ui) fn transcription_local(ui: &mut Ui) {
    *ui = portal_fixture();
    ui.pane = Pane::General;
    transcription_mode::fixture(ui, TranscriptionMode::Remote);
    ui.picker.installed = Some(Vec::new());
    transcription_mode::fixture_confirm_local(ui);
}

/// A new install's first screen: "On this device" or "On my server".
pub(in crate::rune_ui) fn choice(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture(ui, TourStep::Choose);
}

/// On my server: how to start `hex serve`.
pub(in crate::rune_ui) fn guide(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture(ui, TourStep::RemoteGuide);
}

/// The server's address, typed, with Studio found on the local network.
pub(in crate::rune_ui) fn address(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture(ui, TourStep::RemoteAddress);
}

/// The server's address, typed where the local network couldn't be
/// searched.
pub(in crate::rune_ui) fn address_unsearchable(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture_unsearchable(ui);
}

/// The pairing code, typed.
pub(in crate::rune_ui) fn code(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture(ui, TourStep::RemoteCode);
}

/// The server refused the pairing code.
pub(in crate::rune_ui) fn code_refused(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture_refused(ui);
}

/// Paired with a server that has no Model yet, downloading the one picked.
pub(in crate::rune_ui) fn server_model(ui: &mut Ui) {
    *ui = portal_fixture();
    remote_onboarding::fixture(ui, TourStep::RemoteModel);
}
