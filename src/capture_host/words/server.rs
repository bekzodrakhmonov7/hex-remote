//! Annotate in Remote mode (`GLOSSARY.md`): the paired Remote server hears
//! a capture's words with the Server-wide model, one piece per HTTPS
//! request. Each piece gives way on the server to dictation from every
//! Paired device; nothing here loads a model, and a server that doesn't
//! answer fails the piece rather than falling back to one.

use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use super::{HeardPiece, words_from_transcript};
use crate::remote::{Background, Connection, HeardWords};

/// How long a piece keeps giving way to dictation on the server before it
/// fails, as a Local capture waits for dictation on this device.
const PREEMPTED_DEADLINE: Duration = Duration::from_secs(20);
/// Pause before sending a piece dictation came ahead of again.
const PREEMPTED_RETRY: Duration = Duration::from_millis(250);

/// The piece's words, sent once: `None` when dictation came first on the
/// server, so the caller decides whether to send it again.
pub(super) fn piece(connection: &Connection, samples: &[f32]) -> Option<Result<HeardPiece>> {
    if samples.is_empty() {
        return Some(Ok(HeardPiece::default()));
    }
    match connection.transcribe_words(samples) {
        Ok(Background::Heard(HeardWords { transcript, model })) => {
            Some(Ok(words_from_transcript(transcript, model)))
        }
        Ok(Background::Preempted) => None,
        Ok(Background::Failed(reason)) => Some(Err(eyre!(reason))),
        Err(refused) => Some(Err(eyre!(refused.to_string()))),
    }
}

/// The piece's words, sent again while dictation keeps coming first.
pub(super) fn words(connection: &Connection, samples: &[f32]) -> Result<HeardPiece> {
    let started = Instant::now();
    loop {
        if let Some(heard) = piece(connection, samples) {
            return heard;
        }
        if crate::desktop::process_exit::quitting() {
            return Err(eyre!("Hex is quitting"));
        }
        if started.elapsed() >= PREEMPTED_DEADLINE {
            return Err(eyre!(
                "The Remote server kept transcribing dictation ahead of this capture."
            ));
        }
        thread::sleep(PREEMPTED_RETRY);
    }
}

#[cfg(test)]
mod tests {
    use scrawl_capture::audio::RecordedAudio;
    use scrawl_capture::transcribe::Transcriber;

    use super::super::ChosenTranscriber;
    use crate::remote::TempDir;
    use crate::remote::dictation_tests::{files_in, remote_device};
    use crate::transcription::models::TranscriptionModelId;

    #[test]
    fn a_capture_in_remote_mode_is_heard_by_the_server_and_no_model_comes_here() {
        let support = TempDir::new("annotate-device");
        let server_dir = TempDir::new("annotate-server");
        let (_server, heard, _remote) = remote_device(&support, &server_dir);

        // No listener started an engine: only the server can hear it.
        let transcript = ChosenTranscriber
            .transcribe(&RecordedAudio::new(
                vec![0.5; 32_000],
                16_000,
                0,
                Vec::new(),
            ))
            .unwrap()
            .expect("the server heard the capture");

        assert_eq!(transcript.text, "32000 samples, loudest 0.50");
        assert_eq!(
            transcript.model.as_deref(),
            Some(TranscriptionModelId::ParakeetV3.as_str()),
            "the Server-wide model, not this device's choice"
        );
        assert!(!transcript.words.is_empty());
        assert_eq!(heard.lock().unwrap().len(), 1);
        let models = crate::app_paths::models_dir().unwrap();
        assert!(
            !models.exists() || files_in(&models).is_empty(),
            "a model or speech detector file appeared on the device"
        );
    }

    #[test]
    fn a_capture_never_falls_back_to_a_local_model_when_the_server_is_offline() {
        let support = TempDir::new("annotate-offline-device");
        let server_dir = TempDir::new("annotate-offline-server");
        let (server, _heard, _remote) = remote_device(&support, &server_dir);
        drop(server);

        let error = ChosenTranscriber
            .transcribe(&RecordedAudio::new(
                vec![0.5; 32_000],
                16_000,
                0,
                Vec::new(),
            ))
            .unwrap_err();

        assert!(
            error.to_string().contains("“Studio” is unreachable"),
            "{error:#}"
        );
    }
}
