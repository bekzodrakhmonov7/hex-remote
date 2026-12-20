//! The first launch's choice of Transcription mode (`GLOSSARY.md`) and the
//! Remote steps after it: "On this device" goes on to the tour as always;
//! "On my server" walks the guide to `hex serve`, the server's address, the
//! pairing code, and a Model for the server while it has none ready, then
//! joins the tour at its permissions. Back from any Remote step returns to
//! the choice. Nothing downloads on this device until "On this device".

use super::{Effect, Flow, Input, Step};
use crate::app_settings::TranscriptionMode;

/// Where a tour opens: where a quit run left it, else at the choice for a
/// run that never finished onboarding and has no model here yet. People who
/// finished it, and upgraders whose model is already here, chose Local long
/// ago and never see the choice.
pub fn opening_step(resume: Option<Step>, completed: bool, local_model: bool) -> Step {
    match resume {
        Some(step) => step,
        None if completed || local_model => Step::Welcome,
        None => Step::Choose,
    }
}

impl Flow {
    /// At the choice or on a Remote step before the tour's own: nothing
    /// downloads here.
    pub fn choosing(&self) -> bool {
        matches!(
            self.step,
            Step::Choose
                | Step::RemoteGuide
                | Step::RemoteAddress
                | Step::RemoteCode
                | Step::RemoteModel
        )
    }

    pub(super) fn choice(&mut self, input: Input) -> Effect {
        match (self.step, input) {
            (Step::Choose, Input::Choose(mode)) => {
                self.remote = mode == TranscriptionMode::Remote;
                self.step = match mode {
                    TranscriptionMode::Local => Step::Welcome,
                    TranscriptionMode::Remote => Step::RemoteGuide,
                };
                Effect::SetMode(mode)
            }
            (Step::RemoteGuide, Input::Continue) => {
                self.step = Step::RemoteAddress;
                Effect::None
            }
            (Step::RemoteAddress, Input::Continue) => {
                self.step = Step::RemoteCode;
                Effect::None
            }
            (Step::RemoteCode, Input::Continue) => Effect::Pair,
            (Step::RemoteCode, Input::Paired) => {
                self.step = if self.status.transcription_model {
                    self.forward_from(Step::Setup)
                } else {
                    Step::RemoteModel
                };
                Effect::None
            }
            (Step::RemoteModel, Input::Continue) if self.status.transcription_model => {
                self.step = self.forward_from(Step::Setup);
                Effect::None
            }
            (step, Input::Back) if step != Step::Choose && self.choosing() => {
                self.step = Step::Choose;
                Effect::None
            }
            _ => Effect::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        ModelProgress, Observation, PermissionState, Practice, SetupItem, SetupStatus,
    };
    use super::*;

    fn fresh() -> SetupStatus {
        SetupStatus {
            microphone: PermissionState::NeedsRequest,
            accessibility: PermissionState::NeedsSettings,
            transcription_model: false,
        }
    }

    fn granted(model: bool) -> SetupStatus {
        SetupStatus {
            microphone: PermissionState::Ready,
            accessibility: PermissionState::Ready,
            transcription_model: model,
        }
    }

    fn idle() -> ModelProgress {
        ModelProgress::default()
    }

    fn choosing() -> Flow {
        Flow::new(Step::Choose, fresh(), true, true)
    }

    #[test]
    fn the_choice_comes_before_any_download() {
        let mut flow = choosing();
        let mut effects = vec![flow.on(Input::Status(fresh(), idle()))];
        effects.push(flow.on(Input::Grant(SetupItem::Model)));
        effects.push(flow.on(Input::Continue));
        effects.push(flow.on(Input::Status(fresh(), idle())));
        assert!(
            !effects.contains(&Effect::DownloadModel),
            "downloaded before the choice: {effects:?}"
        );
        assert_eq!(flow.step(), Step::Choose);
        assert_eq!(flow.view().model, super::super::ItemStatus::Todo);

        assert_eq!(
            flow.on(Input::Choose(TranscriptionMode::Local)),
            Effect::SetMode(TranscriptionMode::Local)
        );
        assert_eq!(flow.step(), Step::Welcome, "Local goes on to the tour");
        assert_eq!(
            flow.on(Input::Status(fresh(), idle())),
            Effect::DownloadModel,
            "then downloads as the tour always has"
        );
    }

    /// Walks the whole Remote path, the server's status reporting no model
    /// until it downloads one, and returns every effect.
    fn remote_walk(flow: &mut Flow) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut on = |flow: &mut Flow, input| {
            effects.push(flow.on(input));
            effects.push(flow.on(Input::Status(fresh(), idle())));
            effects.push(flow.on(Input::Grant(SetupItem::Model)));
        };
        on(flow, Input::Choose(TranscriptionMode::Remote));
        assert_eq!(flow.step(), Step::RemoteGuide);
        on(flow, Input::Continue);
        assert_eq!(flow.step(), Step::RemoteAddress);
        on(flow, Input::Continue);
        assert_eq!(flow.step(), Step::RemoteCode);
        assert_eq!(flow.on(Input::Continue), Effect::Pair);
        assert_eq!(flow.step(), Step::RemoteCode, "waits for Pairing");
        on(flow, Input::Paired);
        assert_eq!(flow.step(), Step::RemoteModel, "the server has no model");
        on(flow, Input::Continue);
        assert_eq!(flow.step(), Step::RemoteModel, "until it has one");
        effects.push(flow.on(Input::Status(fresh(), idle())));
        effects.push(flow.on(Input::Status(
            SetupStatus {
                transcription_model: true,
                ..fresh()
            },
            idle(),
        )));
        assert_eq!(
            flow.step(),
            Step::Setup,
            "its model ready, on to permissions"
        );
        effects.push(flow.on(Input::Status(granted(true), idle())));
        effects.push(flow.on(Input::Continue));
        effects
    }

    #[test]
    fn the_remote_path_never_downloads_a_model_here() {
        let mut flow = choosing();
        let mut effects = remote_walk(&mut flow);
        assert_eq!(flow.step(), Step::TryIt);
        effects.push(flow.on(Input::Grant(SetupItem::Model)));
        assert!(
            !effects.contains(&Effect::DownloadModel),
            "the Remote path downloaded here: {effects:?}"
        );
        assert!(effects.contains(&Effect::SetMode(TranscriptionMode::Remote)));
    }

    #[test]
    fn the_practice_on_the_remote_path_finishes_the_tour() {
        let mut flow = choosing();
        remote_walk(&mut flow);
        for observation in [
            Observation::Started,
            Observation::Transcribing,
            Observation::Pasted,
        ] {
            flow.on(Input::Dictation(observation));
        }
        assert_eq!(flow.view().practice, Practice::Landed);
        flow.on(Input::Continue);
        assert_eq!(flow.step(), Step::Done);
        assert_eq!(flow.on(Input::Continue), Effect::Finish);
    }

    #[test]
    fn a_server_with_a_model_ready_skips_the_model_step() {
        let mut flow = choosing();
        flow.on(Input::Choose(TranscriptionMode::Remote));
        flow.on(Input::Continue);
        flow.on(Input::Continue);
        flow.on(Input::Status(
            SetupStatus {
                transcription_model: true,
                ..fresh()
            },
            idle(),
        ));
        flow.on(Input::Paired);
        assert_eq!(flow.step(), Step::Setup);
    }

    #[test]
    fn back_returns_to_the_choice_from_every_remote_step() {
        for steps in 0..4 {
            let mut flow = choosing();
            flow.on(Input::Choose(TranscriptionMode::Remote));
            for _ in 0..steps.min(2) {
                flow.on(Input::Continue);
            }
            if steps == 3 {
                flow.on(Input::Paired);
            }
            let at = flow.step();
            assert_eq!(flow.on(Input::Back), Effect::None);
            assert_eq!(flow.step(), Step::Choose, "Back from {at:?}");
            assert_eq!(
                flow.on(Input::Status(fresh(), idle())),
                Effect::None,
                "nothing downloads back at the choice"
            );
            assert_eq!(
                flow.on(Input::Choose(TranscriptionMode::Local)),
                Effect::SetMode(TranscriptionMode::Local),
                "and Local can be chosen there"
            );
        }
        let mut walked = Vec::new();
        let mut flow = choosing();
        flow.on(Input::Choose(TranscriptionMode::Remote));
        walked.push(flow.step());
        flow.on(Input::Continue);
        walked.push(flow.step());
        flow.on(Input::Continue);
        walked.push(flow.step());
        flow.on(Input::Paired);
        walked.push(flow.step());
        assert_eq!(
            walked,
            [
                Step::RemoteGuide,
                Step::RemoteAddress,
                Step::RemoteCode,
                Step::RemoteModel
            ],
            "the loop above covered every Remote step"
        );
    }

    #[test]
    fn back_does_nothing_on_the_tour_s_own_steps() {
        let mut flow = Flow::new(Step::Welcome, fresh(), true, true);
        flow.on(Input::Continue);
        assert_eq!(flow.on(Input::Back), Effect::None);
        assert_eq!(flow.step(), Step::Setup);
        assert_eq!(
            flow.on(Input::Choose(TranscriptionMode::Remote)),
            Effect::None,
            "the choice is made only at the choice"
        );
        assert_eq!(flow.step(), Step::Setup);
    }

    #[test]
    fn people_who_finished_onboarding_never_see_the_choice() {
        assert_eq!(
            opening_step(None, false, false),
            Step::Choose,
            "new install"
        );
        assert_eq!(
            opening_step(None, true, false),
            Step::Welcome,
            "finished onboarding (Run setup again)"
        );
        assert_eq!(
            opening_step(None, false, true),
            Step::Welcome,
            "an upgrader whose model is already here"
        );
        assert_eq!(
            opening_step(Some(Step::Setup), false, false),
            Step::Setup,
            "a quit run resumes where it was"
        );
    }
}
