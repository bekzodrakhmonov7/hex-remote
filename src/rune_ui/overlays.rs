//! The one modal sheet and the one anchored menu a window has open at a time.

use rune::{Cx, El};

use super::controls::Paint;
use super::{Ui, agent_card, calls, explainer, history, picker, sound_sets, vocabulary};

/// The one modal sheet currently open over the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Modal {
    Picker,
    Explainer,
    SoundSets,
    Vocabulary,
    Calls,
    HistoryStats,
    /// General's Agent setup, from the Control with an agent card.
    AgentSetup,
    #[cfg(hex_capture)]
    RoutingRules,
    /// Remote mode's paired server doesn't answer: from the dictation
    /// shortcut, Retry, Open settings, or Use local instead.
    ServerUnreachable,
    /// Remote mode's speech model: the paired server's Models.
    ServerModels,
    /// General's Transcription row: Pairing, or switching to Local.
    Transcription(super::transcription_mode::Sheet),
}

/// The open modal sheet's scrim and panel, onto the window's `layer`.
pub(super) fn modal_layers(ui: &Ui, p: Paint, cx: &mut Cx<Ui>, layer: &mut Vec<El>) {
    match ui.modal {
        Some(Modal::Picker) => layer.extend(picker::modal(ui, p)),
        Some(Modal::Explainer) => layer.extend(explainer::modal(ui, cx, p)),
        Some(Modal::SoundSets) => layer.extend(sound_sets::modal(ui, p)),
        Some(Modal::Vocabulary) => layer.extend(vocabulary::modal(ui, p)),
        Some(Modal::Calls) => layer.extend(calls::modal(ui, p)),
        Some(Modal::HistoryStats) => {
            layer.extend(history::stats_modal(ui, p, cx).into_iter().flatten());
        }
        Some(Modal::AgentSetup) => layer.extend(agent_card::modal(ui, p)),
        #[cfg(hex_capture)]
        Some(Modal::RoutingRules) => layer.extend(super::scrawl::routing_rules::modal(ui, p)),
        Some(Modal::ServerUnreachable) => layer.extend(super::server_unreachable::modal(ui, p)),
        Some(Modal::ServerModels) => layer.extend(super::server_models::modal(ui, p)),
        Some(Modal::Transcription(sheet)) => {
            layer.extend(super::transcription_mode::modal(ui, p, sheet));
        }
        None => {}
    }
}

/// The one anchored menu or popover that is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Menu {
    Microphone,
    /// An input source's model in keyboard model switching.
    InputSourceModel(usize),
    /// An input source's language in keyboard model switching.
    InputSourceLanguage(usize),
    /// The installed models History's Transcribe again offers.
    HistoryAgain,
    /// The language of Transcribe again's chosen model, for that run.
    HistoryAgainLanguage,
    /// The OpenCode thinking variant.
    Variant,
    /// The selected meeting's overflow menu.
    MeetingActions,
    /// The Recordings list's tag filter (Labs › Meeting tags).
    MeetingTagFilter,
    /// The language a meeting is transcribed again in.
    MeetingAgainLanguage,
    /// The calendars meeting reminders read.
    Calendars,
    /// The transformations a mode can add (the Modes pane).
    Transformations,
    /// How long annotations are kept (the Annotate pane).
    #[cfg(hex_capture)]
    CaptureRetention,
    /// A settings row's quiet select, by the row's key.
    Pick(&'static str),
    /// A detected call provider's policy, by its row.
    Call(usize),
}
