//! The seam between the engine thread's command loop and what transcribes.
//!
//! The [`Worker`] receives every [`Command`] in order on the engine thread,
//! keeps the bookkeeping every backend shares (dictation's claim on the
//! engine, the vocabulary a dictation hears, which background work is still
//! current, and idle time), and hands the work itself to its [`Backend`].
//! [`super::Local`] drives a model loaded on this device; `remote::Remote`
//! sends each clip to the paired Remote server instead (Remote mode).

use super::*;

/// What the engine thread drives. Each method handles one command, on the
/// engine thread, in the order the commands arrived.
pub(super) trait Backend: Send {
    /// Drives dictation stream `id` until it finishes, is cancelled, or
    /// another command interrupts it. Commands still to be handled, in
    /// order, are pushed onto `next`.
    fn stream(
        &mut self,
        id: u64,
        cancel: &CancelToken,
        partials: Option<&Partials>,
        head_ignored: usize,
        commands: &Receiver<Command>,
        next: &mut VecDeque<Command>,
    );

    /// Drives a yielding stream (`/streams`) until it finishes, is cancelled,
    /// or any command that is not its own arrives; that command goes onto
    /// `next`.
    fn yielding_stream(
        &mut self,
        id: u64,
        cancel: &CancelToken,
        yielding: Yielding,
        commands: &Receiver<Command>,
        next: &mut VecDeque<Command>,
    );

    /// Transcribes one sealed pause chunk of a dictation still recording.
    fn pre_encode_chunk(&mut self, chunk: pause_chunks::PreEncodeChunk);

    /// Forgets the pause chunks of dictation `session`.
    fn cancel_chunks(&mut self, session: u64);

    /// Finishes a dictation without an open stream: from its pause chunks
    /// when it has them, otherwise its whole clip, reporting `source`.
    fn finish(
        &mut self,
        pause_chunks: Option<pause_chunks::PauseChunkFinish>,
        clip: Vec<f32>,
        offline: Offline,
        source: Source,
        job: Job,
    );

    /// Transcribes a whole clip that waited for any open stream to end.
    fn foreground(&mut self, clip: Vec<f32>, offline: Offline, job: Job);

    /// Runs work that needs the model itself, such as switching it.
    fn run(&mut self, work: Box<dyn FnOnce(&mut Model) + Send>);

    /// Warms an idle model before a dictation's audio reaches it.
    fn prewarm(&mut self);

    /// Drops the model, then loads `selection` in its place.
    fn reload(
        &mut self,
        selection: crate::transcription::models::TranscriptionSelection,
    ) -> std::result::Result<(), String>;

    /// Runs low-priority work; it gets no model unless it is `current`,
    /// meaning no dictation request was sent after it.
    fn background(&mut self, current: bool, work: Background);

    /// Transcribes a clip that gives way to dictation, with its timings,
    /// unless it is no longer `current` (`None`). A backend that holds no
    /// model refuses it.
    fn background_clip(&mut self, current: bool, clip: Vec<f32>, timed: Timed) -> ClipAnswer {
        let _ = (clip, timed);
        current.then(|| Err("this engine holds no speech model".into()))
    }

    /// Runs after every command. `quiet` when nothing is queued and nothing
    /// records, so slow upkeep may run.
    fn settle(&mut self, quiet: bool);

    /// Runs while the engine waits for commands and nothing records; the
    /// last command ended at `since`. With `unload_after`, the model may be
    /// unloaded once idle that long.
    fn idle(&mut self, since: Instant, unload_after: Option<Duration>);
}

/// What the engine shares with its backend: the running job's token, the
/// stalled flag that fails queued jobs, and what callers read about the
/// model.
pub(super) struct Handles {
    pub(super) running: Running,
    pub(super) stalled: Arc<AtomicBool>,
    pub(super) held: Held,
}

/// The engine thread's command loop around its backend.
pub(super) struct Worker<B> {
    backend: B,
    /// When the last command ended.
    idle_since: Instant,
    requests: Arc<AtomicU64>,
    dictating: Arc<AtomicBool>,
}

impl<B: Backend> Worker<B> {
    pub(super) fn new(backend: B, requests: Arc<AtomicU64>, dictating: Arc<AtomicBool>) -> Self {
        Self {
            backend,
            idle_since: Instant::now(),
            requests,
            dictating,
        }
    }

    pub(super) fn run(mut self, commands: Receiver<Command>) {
        // Commands received while a stream was open, handled before new ones.
        let mut next = VecDeque::new();
        loop {
            let Some(command) = next.pop_front().or_else(|| self.wait(&commands)) else {
                return;
            };
            match command {
                Command::Begin {
                    stream,
                    cancel,
                    partials,
                    head_ignored,
                    screen_terms,
                } => {
                    let backend = &mut self.backend;
                    self.dictating.store(true, Ordering::Release);
                    crate::dictation::vocabulary::for_dictation(|| {
                        crate::dictation::vocabulary::for_capture(&screen_terms, || {
                            backend.stream(
                                stream,
                                &cancel,
                                partials.as_ref(),
                                head_ignored,
                                &commands,
                                &mut next,
                            );
                        });
                    });
                    self.dictating.store(false, Ordering::Release);
                }
                Command::BeginYielding {
                    stream,
                    cancel,
                    yielding,
                } => {
                    // Anything already waiting comes first. Dropping `yielding`
                    // on any exit closes the stream's open flag.
                    if next.is_empty() {
                        self.backend
                            .yielding_stream(stream, &cancel, yielding, &commands, &mut next);
                    }
                }
                Command::FinishYielding { reply, .. } => {
                    let _ = reply.send(Err(PREEMPTED.into()));
                }
                // The stream already ended, so its finalize cannot see a
                // later head. It is dropped.
                Command::IgnoreHead { .. } => {}
                Command::PreEncodeChunk(chunk) => {
                    self.dictating.store(true, Ordering::Release);
                    crate::dictation::vocabulary::for_dictation(|| {
                        self.backend.pre_encode_chunk(chunk);
                    });
                    self.dictating.store(false, Ordering::Release);
                }
                Command::CancelChunks { session } => self.backend.cancel_chunks(session),
                Command::Finish {
                    stream,
                    pause_chunks,
                    clip,
                    offline,
                    job,
                    punctuates_downstream: _,
                } => {
                    let source = match stream {
                        // The stream was already closed: its begin failed or
                        // another command interrupted it.
                        Some(_) => Source::Fallback("the live stream was not available".into()),
                        None => Source::Offline,
                    };
                    self.dictating.store(true, Ordering::Release);
                    crate::dictation::vocabulary::for_dictation(|| {
                        self.backend
                            .finish(pause_chunks, clip, offline, source, job);
                    });
                    self.dictating.store(false, Ordering::Release);
                }
                Command::Foreground { clip, offline, job } => {
                    self.backend.foreground(clip, offline, job);
                }
                Command::Run(work) => self.backend.run(work),
                Command::Prewarm => self.backend.prewarm(),
                Command::Reload { selection, reply } => {
                    let _ = reply.send(self.backend.reload(selection));
                }
                Command::Background { generation, work } => {
                    let current = self.requests.load(Ordering::Acquire) == generation;
                    self.backend.background(current, work);
                }
                Command::BackgroundClip {
                    generation,
                    clip,
                    timed,
                    reply,
                } => {
                    let current = self.requests.load(Ordering::Acquire) == generation;
                    let _ = reply.send(self.backend.background_clip(current, clip, timed));
                }
                Command::Shutdown => return,
                // Stale input for a stream that already ended.
                Command::Feed { .. } | Command::Cancel { .. } => {}
            }
            // Only when the engine is quiet: a queued Begin, deferred work,
            // or a recording must never wait behind upkeep.
            self.backend.settle(next.is_empty() && !recording());
            self.idle_since = Instant::now();
        }
    }

    /// The next command. Between commands no request runs, so while nothing
    /// records (a dictation or a meeting) the backend gets idle time, with
    /// Labs › Free memory when idle's delay when it is on.
    fn wait(&mut self, commands: &Receiver<Command>) -> Option<Command> {
        loop {
            let unload_after = crate::labs::unload_idle();
            // Settings may turn Free memory when idle on meanwhile.
            let wait = unload_after.map_or(IDLE_RECHECK, |after| {
                after
                    .saturating_sub(self.idle_since.elapsed())
                    .clamp(Duration::from_millis(1), IDLE_RECHECK)
            });
            match commands.recv_timeout(wait) {
                Ok(command) => return Some(command),
                Err(RecvTimeoutError::Disconnected) => return None,
                // An idle tick, so a toggle change while nothing records
                // reaches the model before a capture opens.
                Err(RecvTimeoutError::Timeout) => {
                    if !recording() {
                        self.backend.idle(self.idle_since, unload_after);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A backend that answers every job with fixed text and never touches
    /// a model, as a backend that transcribes elsewhere would.
    struct Answering {
        reloads: Arc<Mutex<Vec<crate::transcription::models::TranscriptionSelection>>>,
    }

    impl Answering {
        fn answer(job: Job, text: &str, source: Source) {
            job.finish(Ok(Transcribed {
                model: None,
                text: text.into(),
                language: Some("en".into()),
                ocr_prompt: None,
                source,
                finish_ms: 0,
            }));
        }
    }

    impl Backend for Answering {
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
            _: Vec<f32>,
            _: Offline,
            source: Source,
            job: Job,
        ) {
            Self::answer(job, "finished elsewhere", source);
        }
        fn foreground(&mut self, _: Vec<f32>, _: Offline, job: Job) {
            Self::answer(job, "heard elsewhere", Source::Offline);
        }
        fn run(&mut self, _: Box<dyn FnOnce(&mut Model) + Send>) {}
        fn prewarm(&mut self) {}
        fn reload(
            &mut self,
            selection: crate::transcription::models::TranscriptionSelection,
        ) -> std::result::Result<(), String> {
            self.reloads.lock().unwrap().push(selection);
            Err("no room for that model".into())
        }
        fn background(&mut self, _: bool, work: Background) {
            work(None);
        }
        fn settle(&mut self, _: bool) {}
        fn idle(&mut self, _: Instant, _: Option<Duration>) {}
    }

    fn never_offline() -> Offline {
        Box::new(|_, _| panic!("the backend transcribes; the local offline path never runs"))
    }

    #[test]
    fn the_engine_thread_hands_its_jobs_to_its_backend() {
        let reloads = Arc::default();
        let engine = TranscriptionEngine::with_backend(Held::default(), |_| Answering {
            reloads: Arc::clone(&reloads),
        })
        .unwrap();

        let heard = engine
            .foreground(vec![0.0; 1_600], never_offline())
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(heard.text, "heard elsewhere");
        assert_eq!(heard.language.as_deref(), Some("en"));

        let finished = engine
            .finish_with(None, vec![0.0; 1_600], never_offline())
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(finished.text, "finished elsewhere");
        assert_eq!(finished.source, Source::Offline);

        let selection = crate::transcription::models::TranscriptionSelection {
            model: crate::transcription::models::TranscriptionModelId::ParakeetV3,
            language: "en".into(),
        };
        let reply = engine.reload(selection.clone()).unwrap().recv().unwrap();
        assert_eq!(reply, Err("no room for that model".into()));
        assert_eq!(*reloads.lock().unwrap(), [selection]);

        assert_eq!(engine.background(|_| ()).unwrap(), None);
        assert!(
            !engine.streams(),
            "an empty held state never claims to stream"
        );
    }
}
