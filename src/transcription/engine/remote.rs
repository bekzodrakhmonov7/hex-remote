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
use crate::remote::link::Link;

pub(super) struct Remote {
    connection: Connection,
    running: Running,
    stalled: Arc<AtomicBool>,
    /// Where each answer goes, for "Server unreachable" and Retry.
    link: Arc<Link>,
    /// This engine's ticket on `link`.
    ticket: u64,
}

impl Remote {
    pub(super) fn new(connection: Connection, link: Arc<Link>, handles: Handles) -> Self {
        let ticket = link.attach(connection.clone());
        Self {
            connection,
            running: handles.running,
            stalled: handles.stalled,
            link,
            ticket,
        }
    }

    /// Sends `clip`; a dictation's clip (`hold`) the server didn't take is
    /// held in memory for Retry.
    fn transcribe(&mut self, clip: Vec<f32>, source: Source, job: Job, hold: bool) {
        if job.cancel.is_cancelled() {
            job.finish(Err("transcription was abandoned".into()));
            return;
        }
        let started = Instant::now();
        self.stalled.store(false, Ordering::Release);
        self.running.enter(&job.cancel);
        job.start();
        let heard = self.connection.transcribe(&clip);
        if let Err(reason) = &heard {
            tracing::warn!(%reason, "the Remote server didn't transcribe a clip");
        }
        let result = match &heard {
            Ok(heard) => Ok(Transcribed {
                model: heard.model,
                text: heard.text.trim().to_owned(),
                language: heard.language.clone(),
                ocr_prompt: None,
                source,
                finish_ms: started.elapsed().as_millis() as u64,
            }),
            Err(reason) => Err(reason.to_string()),
        };
        self.link.heard(self.ticket, &heard, clip, hold);
        job.finish(result);
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.link.detach(self.ticket);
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
        self.transcribe(clip, source, job, true);
    }

    fn foreground(&mut self, clip: Vec<f32>, _: Offline, job: Job) {
        self.transcribe(clip, Source::Offline, job, false);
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
    /// transcribes, reporting to this device's link, which a watcher keeps
    /// asking the server.
    pub(crate) fn start_remote(connection: Connection) -> Result<Self> {
        crate::remote::link::watch();
        Self::start_remote_linked(connection, crate::remote::link::global().clone())
    }

    /// [`Self::start_remote`] reporting to `link`.
    pub(crate) fn start_remote_linked(connection: Connection, link: Arc<Link>) -> Result<Self> {
        Self::with_backend(Held::default(), |handles| {
            Remote::new(connection, link, handles)
        })
    }
}
