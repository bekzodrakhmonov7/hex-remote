//! The Remote backend: every clip goes to the paired Remote server, which
//! transcribes it with the Server-wide model and answers with text
//! (`GLOSSARY.md`). Nothing here loads, downloads, or runs a model, and a
//! failed request fails its job: it never falls back to a local model.
//!
//! It holds no model, so the engine reports none: live streams, pause
//! chunks, and model work never open, and every dictation reaches
//! [`Backend::finish`] with its whole clip. Callers (dictation on every OS,
//! `/streams`, Annotate) don't change.

use super::backend::{Backend, Handles};
use super::*;
use crate::remote::Connection;

pub(super) struct Remote {
    connection: Connection,
    running: Running,
    stalled: Arc<AtomicBool>,
}

impl Remote {
    pub(super) fn new(connection: Connection, handles: Handles) -> Self {
        Self {
            connection,
            running: handles.running,
            stalled: handles.stalled,
        }
    }

    fn transcribe(&mut self, clip: Vec<f32>, source: Source, job: Job) {
        if job.cancel.is_cancelled() {
            job.finish(Err("transcription was abandoned".into()));
            return;
        }
        let started = Instant::now();
        self.stalled.store(false, Ordering::Release);
        self.running.enter(&job.cancel);
        job.start();
        let result = self.connection.transcribe(&clip).map(|heard| Transcribed {
            model: heard.model,
            text: heard.text.trim().to_owned(),
            language: heard.language,
            ocr_prompt: None,
            source,
            finish_ms: started.elapsed().as_millis() as u64,
        });
        if let Err(reason) = &result {
            tracing::warn!(%reason, "the Remote server didn't transcribe a clip");
        }
        job.finish(result);
    }
}

impl Backend for Remote {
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

    /// The whole clip goes to the server; pause chunks never open here.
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

    /// Work that needs a local model has none to run on.
    fn run(&mut self, _: Box<dyn FnOnce(&mut Model) + Send>) {}

    fn prewarm(&mut self) {}

    fn reload(
        &mut self,
        _: crate::transcription::models::TranscriptionSelection,
    ) -> std::result::Result<(), String> {
        Err("transcription runs on the Remote server, so this device loads no model".into())
    }

    fn background(&mut self, _: bool, work: Background) {
        work(None);
    }

    fn settle(&mut self, _: bool) {}

    fn idle(&mut self, _: Instant, _: Option<Duration>) {}
}

impl TranscriptionEngine {
    /// An engine whose every clip the Remote server behind `connection`
    /// transcribes.
    pub(crate) fn start_remote(connection: Connection) -> Result<Self> {
        Self::with_backend(Held::default(), |handles| Remote::new(connection, handles))
    }
}
