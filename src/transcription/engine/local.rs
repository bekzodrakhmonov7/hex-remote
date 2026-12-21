//! The local backend: a speech model loaded on this device, owned by the
//! engine thread, that runs all of its inference.

use super::backend::{Backend, Handles};
use super::*;

/// Drives the model loaded on this device.
pub(super) struct Local {
    /// Explicit lifecycle of the owned model: empty, loaded, parked, or
    /// reload-failed.
    pub(super) slot: ModelSlot,
    pub(super) running: Running,
    stalled: Arc<AtomicBool>,
    pub(super) held: Held,
    pub(super) chunk_cache: Option<pause_chunks::ChunkCache>,
}

impl Local {
    pub(super) fn new(slot: ModelSlot, handles: Handles) -> Self {
        let Handles {
            running,
            stalled,
            held,
        } = handles;
        Self {
            slot,
            running,
            stalled,
            held,
            chunk_cache: None,
        }
    }

    /// Unloads a loaded GGUF model, freeing its memory, and keeps its
    /// selection to reload. Apple Speech stays: it holds no model of Hex's.
    fn park(&mut self) {
        let Some(selection) = self.slot.park() else {
            return;
        };
        tracing::info!(model = ?selection.model, "unloaded the idle speech model");
        // The device goes with the model: `hex status` must not keep naming it.
        self.publish_slot();
    }

    /// Adopts a changed Labs › Faster live text or env geometry while
    /// nothing records. A loaded model re-probes; an unloaded one takes the
    /// change when it next loads, and one the gated probe never cleared
    /// stays off.
    fn refresh_stream(&mut self) {
        if let Some(model) = self.slot.model_mut() {
            model.refresh_stream();
        }
    }

    /// The model, reloading an unloaded or previously failed one first. Audio
    /// sent meanwhile waits in the queue, so nothing recorded is lost.
    pub(super) fn model(&mut self) -> Option<&mut Model> {
        reload_if_parked(&mut self.slot, &self.held)
    }

    /// Publishes the current model slot's selection, device, and streaming
    /// capability atomically.
    pub(super) fn publish_slot(&self) {
        *self.held.lock().unwrap_or_else(|error| error.into_inner()) = self.slot.snapshot();
    }

    fn run_offline(&mut self, clip: Vec<f32>, offline: Offline, source: Source, job: Job) {
        if job.cancel.is_cancelled() {
            // Its waiter already gave up on it.
            job.finish(Err("transcription was abandoned".into()));
            return;
        }
        let started = Instant::now();
        self.start(&job);
        self.offline(clip, offline, source, started, job);
    }

    /// Starts a job's clock. The engine is evidently moving again.
    pub(super) fn start(&self, job: &Job) {
        self.stalled.store(false, Ordering::Release);
        job.start();
    }

    pub(super) fn offline(
        &mut self,
        clip: Vec<f32>,
        offline: Offline,
        source: Source,
        started: Instant,
        job: Job,
    ) {
        self.running.enter(&job.cancel);
        let Some(model) = self.model() else {
            let reason = match self.slot.reload_error() {
                Some(error) => format!("the speech model could not be reloaded: {error}"),
                None => "the speech model could not be reloaded".into(),
            };
            job.finish(Err(reason));
            return;
        };
        let result = crate::transcription::gguf_session::with_job_cancel(&job.cancel, || {
            offline(model, clip)
        })
        .map(|heard| Transcribed {
            model: model_id(model),
            text: heard.text.trim().to_string(),
            language: heard.language,
            ocr_prompt: heard.ocr_prompt,
            source,
            finish_ms: started.elapsed().as_millis() as u64,
        });
        // An offline run may switch the model (macOS activates a selection).
        self.publish_slot();
        job.finish(result);
    }
}

impl Backend for Local {
    fn stream(
        &mut self,
        id: u64,
        cancel: &CancelToken,
        partials: Option<&Partials>,
        head_ignored: usize,
        commands: &Receiver<Command>,
        next: &mut VecDeque<Command>,
    ) {
        self.chunk_cache = None;
        let options = self
            .model()
            .and_then(|model| model.stream_options().cloned());
        let Some(options) = options else {
            let loaded = self.slot.model().is_some();
            let model_streams = self.slot.model().and_then(|model| {
                let selection = model.gguf_selection()?;
                Some(slot::streams_somewhere(model, selection))
            });
            match loaded {
                true => tracing::info!(
                    stream = id,
                    live_text = partials.is_some(),
                    model_streams,
                    "a live stream was requested but this model can't stream on its device; transcribing the whole clip"
                ),
                false => tracing::info!(
                    stream = id,
                    live_text = partials.is_some(),
                    "a live stream was requested but no speech model is loaded; transcribing the whole clip"
                ),
            }
            return;
        };
        self.running.enter(cancel);
        let begun = Instant::now();
        let mut stats = FeedStats::default();
        let stalled = &self.stalled;
        let Some(model) = self.slot.model_mut() else {
            return;
        };
        let trailing_silence = stream_trailing_silence(model);
        let closing_mark = stream_requires_closing_mark(model);
        let opening_slack = stream_opening_slack(model);
        let ended = model.with_stream(&options, cancel, |stream| {
            let mut capped = PauseCap::new(stream, trailing_silence)
                .ignoring_head(head_ignored)
                .opening_slack(opening_slack);
            let ended = drive_stream(
                id,
                &mut capped,
                commands,
                stalled,
                partials,
                next,
                &mut stats,
            );
            stats.pauses_dropped_ms = capped.dropped / 16;
            ended
        });
        let FeedStats {
            feed_ms,
            feeds,
            partials: changes,
            pauses_dropped_ms,
        } = stats;
        match ended {
            Ok(StreamEnd::Finished {
                result,
                clip,
                offline,
                job,
                started,
                punctuates_downstream,
            }) => {
                tracing::info!(
                    audio_ms = clip.len() / 16,
                    stream_ms = begun.elapsed().as_millis(),
                    feeds,
                    feed_ms,
                    partials = changes,
                    pauses_dropped_ms,
                    finish_ms = started.elapsed().as_millis(),
                    "finished live stream"
                );
                let result = result
                    .and_then(|text| check_closing_mark(text, closing_mark, punctuates_downstream));
                match result {
                    Ok(text) => job.finish(Ok(Transcribed {
                        model: model_id(model),
                        text,
                        language: None,
                        ocr_prompt: None,
                        source: Source::Stream,
                        finish_ms: started.elapsed().as_millis() as u64,
                    })),
                    Err(_) if job.cancel.is_cancelled() => {
                        job.finish(Err("transcription was abandoned".into()));
                    }
                    Err(reason) => {
                        tracing::warn!(%reason, "live stream unusable; transcribing the full clip");
                        self.offline(clip, offline, Source::Fallback(reason), started, job);
                    }
                }
            }
            Ok(StreamEnd::Cancelled) | Ok(StreamEnd::Disconnected) => {}
            Ok(StreamEnd::Interrupted(command)) => {
                // The capture goes on without its stream (a model switch):
                // its text stops, so the plate hides.
                if let Some(partials) = partials {
                    partials.publish(Partial::default());
                }
                next.push_back(command);
            }
            Err(error) => tracing::warn!(%error, "could not begin a live stream"),
        }
    }

    fn yielding_stream(
        &mut self,
        id: u64,
        cancel: &CancelToken,
        yielding: Yielding,
        commands: &Receiver<Command>,
        next: &mut VecDeque<Command>,
    ) {
        if cancel.is_cancelled() {
            return;
        }
        let options = self
            .model()
            .and_then(|model| model.stream_options().cloned());
        let Some(options) = options else {
            return;
        };
        self.running.enter(cancel);
        let Some(model) = self.slot.model_mut() else {
            return;
        };
        let ended = model.with_stream(&options, cancel, |stream| {
            drive_yielding(id, stream, commands, yielding, next)
        });
        match ended {
            Ok(Some(command)) => next.push_back(command),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "could not begin a yielding stream"),
        }
    }

    fn pre_encode_chunk(&mut self, chunk: pause_chunks::PreEncodeChunk) {
        self.encode_chunk(chunk);
    }

    fn cancel_chunks(&mut self, session: u64) {
        if self
            .chunk_cache
            .as_ref()
            .is_some_and(|cache| cache.matches(session))
        {
            self.chunk_cache = None;
        }
    }

    fn finish(
        &mut self,
        pause_chunks: Option<pause_chunks::PauseChunkFinish>,
        clip: Vec<f32>,
        offline: Offline,
        source: Source,
        job: Job,
    ) {
        if let Some(finish) = pause_chunks {
            self.run_chunked_finish(finish, clip, offline, job);
        } else {
            self.chunk_cache = None;
            self.run_offline(clip, offline, source, job);
        }
    }

    fn foreground(&mut self, clip: Vec<f32>, offline: Offline, job: Job) {
        self.run_offline(clip, offline, Source::Offline, job);
    }

    #[cfg(target_os = "macos")]
    fn run(&mut self, work: Box<dyn FnOnce(&mut Model) + Send>) {
        self.chunk_cache = None;
        if let Some(model) = self.slot.model_mut() {
            work(model);
        } else {
            // Switching from a parked or failed-reload slot runs on a fresh
            // warm transcriber so a broken parked model cannot block a
            // switch; if activation fails, the previous slot stays intact.
            let mut model = Model::default();
            work(&mut model);
            if model.active().is_some() {
                self.slot = ModelSlot::loaded(model);
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn run(&mut self, work: Box<dyn FnOnce(&mut Model) + Send>) {
        self.chunk_cache = None;
        if let Some(model) = self.model() {
            work(model);
        }
    }

    fn prewarm(&mut self) {
        if let Some(model) = self.slot.model_mut()
            && let Err(error) = model.prewarm()
        {
            tracing::warn!(
                error = format!("{error:#}"),
                "could not prewarm the idle speech model"
            );
        }
    }

    fn reload(
        &mut self,
        selection: crate::transcription::models::TranscriptionSelection,
    ) -> std::result::Result<(), String> {
        self.chunk_cache = None;
        tracing::info!(model = ?selection.model, "replacing the speech model in place");
        // Drop the running model first so its GPU memory is free before
        // loading the replacement.
        self.slot = ModelSlot::parked(selection);
        match self.model() {
            Some(_) => Ok(()),
            None => Err(self
                .slot
                .reload_error()
                .unwrap_or("the speech model could not be reloaded")
                .to_string()),
        }
    }

    fn background(&mut self, current: bool, work: Background) {
        work(if current { self.model() } else { None });
    }

    fn background_clip(&mut self, current: bool, clip: Vec<f32>, timed: Timed) -> ClipAnswer {
        if !current {
            return None;
        }
        Some(match self.model() {
            Some(model) => timed(model, clip),
            None => Err(self
                .slot
                .reload_error()
                .unwrap_or("the speech model isn't loaded")
                .to_string()),
        })
    }

    fn settle(&mut self, quiet: bool) {
        // Any command may load or switch the model. A parked engine has no
        // model, so it leaves the last word alone.
        if let Some(model) = self.slot.model() {
            publish_out_of_memory(model);
        }
        if quiet {
            self.refresh_stream();
        }
        self.publish_slot();
    }

    /// Adopts a changed Labs › Faster live text while idle and, with Labs ›
    /// Free memory when idle on, unloads the model once idle long enough.
    fn idle(&mut self, since: Instant, unload_after: Option<Duration>) {
        self.refresh_stream();
        if unload_after.is_some_and(|after| since.elapsed() >= after) {
            self.park();
        }
    }
}

pub(super) fn reload_if_parked<'a>(slot: &'a mut ModelSlot, held: &Held) -> Option<&'a mut Model> {
    if let Some(selection) = slot.reload_target() {
        let started = Instant::now();
        match reload(&selection) {
            Ok(model) => {
                tracing::info!(
                    model = ?selection.model,
                    load_ms = started.elapsed().as_millis(),
                    "reloaded the speech model"
                );
                *slot = ModelSlot::loaded(model);
            }
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not reload the speech model"
                );
                *slot = ModelSlot::ReloadFailed {
                    selection,
                    error: error.to_string(),
                };
            }
        }
        *held.lock().unwrap_or_else(|error| error.into_inner()) = slot.snapshot();
    }
    slot.model_mut()
}

/// The model `selection` loads into, prewarmed, as the engine held it.
#[cfg(target_os = "macos")]
fn reload(selection: &crate::transcription::models::TranscriptionSelection) -> Result<Model> {
    let mut model = Model::default();
    model.activate(selection)?.prewarm()?;
    Ok(model)
}

#[cfg(not(target_os = "macos"))]
fn reload(selection: &crate::transcription::models::TranscriptionSelection) -> Result<Model> {
    let model = Model::load(selection)?;
    publish_out_of_memory(&model);
    Ok(model)
}
