//! Remote mode's fixtures: the listener reporting Server unreachable, and
//! the prompt the dictation shortcut opens then.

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
