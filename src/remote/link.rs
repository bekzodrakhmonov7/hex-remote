//! Whether this device's paired Remote server answers, and the dictation clip
//! whose upload failed (`GLOSSARY.md`: a failed Remote transcription never
//! silently falls back to Local).
//!
//! The Remote engine reports every clip here and a watcher asks the server
//! every [`WATCH_EVERY`], so every OS's listener status, tray, and HUD can say
//! "Server unreachable" before the person speaks. While it is unreachable the
//! dictation shortcut records nothing and asks the window for the prompt
//! (Retry, Open settings, Use local instead). A clip the server didn't take
//! is held only here, in memory, until Retry sends it again, a later
//! dictation goes through, or Hex quits: it is never written down.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use zeroize::Zeroizing;

use super::client::{Connection, Refused, ServerState, ServerTranscript};
use crate::desktop::host::ListenerStatus;

/// How often the watcher asks a paired server how it is.
const WATCH_EVERY: Duration = Duration::from_secs(20);
/// How long the HUD says "Server unreachable" after a refused press.
const NOTICE_VISIBLE: Duration = Duration::from_secs(3);

/// What Retry found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Retried {
    /// The held clip went through; its text.
    Transcribed(String),
    /// Nothing was held, and the server answers again.
    Reachable,
    /// The server still doesn't answer; the clip stays held.
    Unreachable(String),
    /// The server answered but refused; a held clip stays held.
    Failed(String),
    /// No Remote engine runs on this device.
    NotPaired,
}

#[derive(Default)]
struct State {
    connection: Option<Connection>,
    /// Which engine attached `connection`, so an older one that stops later
    /// doesn't take a newer one's away.
    engine: u64,
    unreachable: bool,
    held: HeldClip,
    /// Counts clips held, so a Retry lets go only of the clip it sent, never
    /// one a later dictation held meanwhile.
    holds: u64,
}

/// A dictation clip nothing answered for, kept only in memory and zeroed
/// when it goes.
type HeldClip = Option<Zeroizing<Vec<f32>>>;

/// One device's view of its paired server. [`global`] is the one every OS's
/// listener, tray, and window read; a test makes its own.
#[derive(Default)]
pub(crate) struct Link {
    state: Mutex<State>,
    engines: AtomicU64,
    prompt: AtomicBool,
}

impl Link {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// A Remote engine started on `connection`; returns its ticket for
    /// [`Self::detach`]. Nothing is known about the server yet.
    pub(crate) fn attach(&self, connection: Connection) -> u64 {
        let engine = self.engines.fetch_add(1, Ordering::Relaxed) + 1;
        *self.lock() = State {
            connection: Some(connection),
            engine,
            ..State::default()
        };
        engine
    }

    /// The engine with ticket `engine` stopped; its held clip goes with it.
    pub(crate) fn detach(&self, engine: u64) {
        let mut state = self.lock();
        if state.engine == engine {
            *state = State::default();
        }
    }

    /// The running engine's ticket and connection.
    fn current(&self) -> Option<(u64, Connection)> {
        let state = self.lock();
        let connection = state.connection.clone()?;
        Some((state.engine, connection))
    }

    /// Records what the server said to engine `engine`'s request. An answer
    /// that arrives after that engine stopped (Use local instead) changes
    /// nothing, so it can't leave Local mode showing Server unreachable.
    fn record(&self, engine: u64, unreachable: bool, held: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        if state.engine == engine && state.connection.is_some() {
            state.unreachable = unreachable;
            held(&mut state);
        }
    }

    /// How the server answered one of `engine`'s dictation clips. A clip
    /// nothing answered for is held for Retry when `hold`; one that went
    /// through lets go of any older held clip, since the person dictated
    /// again. A clip the server refused is not held: sending it again
    /// can't go differently.
    pub(crate) fn heard(
        &self,
        engine: u64,
        result: &Result<ServerTranscript, Refused>,
        clip: Vec<f32>,
        hold: bool,
    ) {
        let unreachable = matches!(result, Err(Refused::Unreachable(_)));
        self.record(engine, unreachable, |state| match result {
            Ok(_) if hold => state.held = None,
            Err(Refused::Unreachable(_)) if hold => {
                state.held = Some(Zeroizing::new(clip));
                state.holds += 1;
            }
            _ => {}
        });
    }

    pub(crate) fn unreachable(&self) -> bool {
        self.lock().unreachable
    }

    pub(crate) fn holding(&self) -> bool {
        self.lock().held.is_some()
    }

    /// What the listener shows: "Server unreachable" in place of Enabled, so
    /// a dictation under way keeps its own status.
    pub(crate) fn status(&self, status: ListenerStatus) -> ListenerStatus {
        if status == ListenerStatus::Enabled && self.unreachable() {
            ListenerStatus::ServerUnreachable
        } else {
            status
        }
    }

    /// Asks the server how it is now.
    pub(crate) fn probe(&self) {
        if let Some((engine, connection)) = self.current() {
            self.checked(engine, &connection.check());
        }
    }

    fn checked(&self, engine: u64, state: &ServerState) {
        self.record(engine, matches!(state, ServerState::Unreachable(_)), |_| {});
    }

    /// Whether the dictation shortcut must record nothing: the server is
    /// unreachable, so the press asks for the prompt instead.
    pub(crate) fn refuses_dictation(&self) -> bool {
        let refused = self.unreachable();
        if refused {
            self.prompt.store(true, Ordering::Release);
        }
        refused
    }

    /// Whether a press asked for the prompt since the window last looked.
    pub(crate) fn take_prompt(&self) -> bool {
        self.prompt.swap(false, Ordering::AcqRel)
    }

    /// Sends the held clip again, or with none held asks the server how it
    /// is. Blocks for the request; the window calls it off its thread.
    pub(crate) fn retry(&self) -> Retried {
        let Some((engine, connection)) = self.current() else {
            return Retried::NotPaired;
        };
        let (held, holds) = {
            let state = self.lock();
            (state.held.clone(), state.holds)
        };
        let Some(clip) = held else {
            let state = connection.check();
            self.checked(engine, &state);
            return match state {
                ServerState::Reachable(_) => Retried::Reachable,
                ServerState::Unreachable(reason) => Retried::Unreachable(reason),
                refused => Retried::Failed(refused.message()),
            };
        };
        let result = connection.transcribe(&clip);
        let unreachable = matches!(result, Err(Refused::Unreachable(_)));
        self.record(engine, unreachable, |state| {
            if result.is_ok() && state.holds == holds {
                state.held = None;
            }
        });
        match result {
            Ok(heard) => Retried::Transcribed(heard.text.trim().to_owned()),
            Err(Refused::Unreachable(reason)) => Retried::Unreachable(reason),
            Err(Refused::Answered(reason)) => Retried::Failed(reason),
        }
    }
}

/// The device's one link to its paired server.
pub(crate) fn global() -> &'static Arc<Link> {
    static GLOBAL: LazyLock<Arc<Link>> = LazyLock::new(Arc::default);
    &GLOBAL
}

/// Asks the paired server how it is every [`WATCH_EVERY`], from the first
/// Remote engine on, so the status turns before anyone presses the shortcut.
pub(crate) fn watch() {
    static WATCHING: OnceLock<()> = OnceLock::new();
    WATCHING.get_or_init(|| {
        let spawned = std::thread::Builder::new()
            .name("hex-remote-watch".into())
            .spawn(|| {
                loop {
                    global().probe();
                    std::thread::sleep(WATCH_EVERY);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "couldn't watch the Remote server");
        }
    });
}

type Opener = Box<dyn Fn() + Send + Sync>;

static OPENER: OnceLock<Opener> = OnceLock::new();

/// How the window shows the prompt when a press asks for it.
pub(crate) fn set_prompt_opener(open: impl Fn() + Send + Sync + 'static) {
    let _ = OPENER.set(Box::new(open));
}

/// The dictation shortcut's check on every OS, before it records: while the
/// server is unreachable the press records nothing, the HUD says so, the
/// window opens the prompt, and the server is asked again.
pub(crate) fn refuse_shortcut() -> bool {
    if !global().refuses_dictation() {
        return false;
    }
    tracing::info!("the Remote server is unreachable; the shortcut opened the prompt");
    crate::rune_ui::live_text::show_notice(
        crate::desktop::i18n::tr("Server unreachable").to_owned(),
        NOTICE_VISIBLE,
    );
    if let Some(open) = OPENER.get() {
        open();
    }
    let _ = std::thread::Builder::new()
        .name("hex-remote-probe".into())
        .spawn(|| global().probe());
    true
}

/// [`Link::status`] for this device.
pub(crate) fn shown(status: ListenerStatus) -> ListenerStatus {
    global().status(status)
}
