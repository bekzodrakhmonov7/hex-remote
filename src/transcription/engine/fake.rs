//! A test engine whose thread answers every clip with a caller's function
//! and never loads a model: a stand-in for a real model wherever the engine
//! itself is not what a test exercises (`hex serve`'s Seam 1 tests). Work
//! that gives way to dictation still does, as a real model's would.

use super::backend::Backend;
use super::*;

/// Turns one whole clip into text.
pub(crate) type Answer = Box<dyn Fn(Vec<f32>) -> std::result::Result<String, String> + Send>;

struct Fake {
    model: crate::transcription::models::TranscriptionModelId,
    answer: Answer,
    held: Held,
}

/// What the fake reports holding: `selection`, loaded and not streaming.
fn loaded(selection: crate::transcription::models::TranscriptionSelection) -> HeldState {
    HeldState::Loaded {
        selection: Some(selection),
        backend: None,
        streams: false,
        model_streams: false,
    }
}

impl Fake {
    fn transcribe(&self, clip: Vec<f32>, source: Source, job: Job) {
        job.start();
        let result = (self.answer)(clip).map(|text| Transcribed {
            model: Some(self.model),
            text,
            language: None,
            ocr_prompt: None,
            source,
            finish_ms: 0,
        });
        job.finish(result);
    }
}

impl Backend for Fake {
    fn stream(
        &mut self,
        _: u64,
        _: &CancelToken,
        _: Option<&Partials>,
        _: usize,
        _: &Receiver<Command>,
        _: &mut VecDeque<Command>,
    ) {
    }

    fn yielding_stream(
        &mut self,
        _: u64,
        _: &CancelToken,
        _: Yielding,
        _: &Receiver<Command>,
        _: &mut VecDeque<Command>,
    ) {
    }

    fn pre_encode_chunk(&mut self, _: pause_chunks::PreEncodeChunk) {}

    fn cancel_chunks(&mut self, _: u64) {}

    fn finish(
        &mut self,
        _: Option<pause_chunks::PauseChunkFinish>,
        clip: Vec<f32>,
        _: Offline,
        source: Source,
        job: Job,
    ) {
        self.transcribe(clip, source, job);
    }

    fn foreground(&mut self, clip: Vec<f32>, _: Offline, job: Job) {
        self.transcribe(clip, Source::Offline, job);
    }

    fn run(&mut self, _: Box<dyn FnOnce(&mut Model) + Send>) {}

    fn prewarm(&mut self) {}

    /// Switches at once: nothing loads, only what it reports changes.
    fn reload(
        &mut self,
        selection: crate::transcription::models::TranscriptionSelection,
    ) -> std::result::Result<(), String> {
        self.model = selection.model;
        *self.held.lock().unwrap_or_else(|error| error.into_inner()) = loaded(selection);
        Ok(())
    }

    fn background(&mut self, _: bool, work: Background) {
        work(None);
    }

    /// The answer as one segment spanning the clip.
    fn background_clip(&mut self, current: bool, clip: Vec<f32>, _: Timed) -> ClipAnswer {
        if !current {
            return None;
        }
        let end_ms = (clip.len() / 16) as i64;
        Some((self.answer)(clip).map(|text| {
            let text = text.trim().to_owned();
            crate::transcription::transcript::Transcript {
                segments: vec![crate::transcription::transcript::TranscriptSegment {
                    start_ms: 0,
                    end_ms,
                    text: text.clone(),
                }],
                text,
                words: Vec::new(),
            }
        }))
    }

    fn settle(&mut self, _: bool) {}

    fn idle(&mut self, _: Instant, _: Option<Duration>) {}
}

impl TranscriptionEngine {
    /// A running engine that reports holding `selection` and answers every
    /// clip with `answer`; a reload switches what it reports holding.
    pub(crate) fn fake(
        selection: crate::transcription::models::TranscriptionSelection,
        answer: Answer,
    ) -> Self {
        let model = selection.model;
        let held = Held::new(Mutex::new(loaded(selection)));
        Self::with_backend(held, |handles| Fake {
            model,
            answer,
            held: handles.held,
        })
        .expect("the fake engine's thread")
    }
}
