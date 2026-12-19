//! Remote mode's fixtures: the listener reporting Server unreachable, the
//! prompt the dictation shortcut opens then, and the server's Models.

use super::super::server_models;
use super::super::server_unreachable::{self, Step};
use super::super::{Pane, Ui};
use super::portal_fixture;
use crate::desktop::host::ListenerStatus;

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
