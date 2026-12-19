//! A test engine whose thread answers every clip with a caller's function
//! and never loads a model: a stand-in for a real model wherever the engine
//! itself is not what a test exercises (`hex serve`'s Seam 1 tests).

use super::backend::Backend;
use super::*;

/// Turns one whole clip into text.
pub(crate) type Answer = Box<dyn Fn(Vec<f32>) -> std::result::Result<String, String> + Send>;

struct Fake {
    model: crate::transcription::models::TranscriptionModelId,
    answer: Answer,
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

    fn reload(
        &mut self,
        _: crate::transcription::models::TranscriptionSelection,
    ) -> std::result::Result<(), String> {
        Err("a fake engine holds no model".into())
    }

    fn background(&mut self, _: bool, work: Background) {
        work(None);
    }

    fn settle(&mut self, _: bool) {}

    fn idle(&mut self, _: Instant, _: Option<Duration>) {}
}

impl TranscriptionEngine {
    /// A running engine that reports holding `selection` and answers every
    /// clip with `answer`.
    pub(crate) fn fake(
        selection: crate::transcription::models::TranscriptionSelection,
        answer: Answer,
    ) -> Self {
        let model = selection.model;
        let held = Held::new(Mutex::new(HeldState::Loaded {
            selection: Some(selection),
            backend: None,
            streams: false,
            model_streams: false,
        }));
        Self::with_backend(held, |_| Fake { model, answer }).expect("the fake engine's thread")
    }
}
