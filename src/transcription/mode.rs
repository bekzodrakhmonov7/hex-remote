//! The applied Transcription mode, for the code that would download a speech
//! model or the speech detector onto this device. In Remote mode the Remote
//! server owns every model, so nothing here downloads one (`GLOSSARY.md`).

use std::sync::Mutex;

use crate::app_settings::{RemoteServer, TranscriptionMode};
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
static REMOTE: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static REMOTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Remote mode on every thread, for a test whose work runs on threads it
/// starts ([`remote_on_every_thread_for_test`]).
#[cfg(test)]
static REMOTE_EVERYWHERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Settings › Transcription as this process applied it.
pub(crate) fn set(mode: TranscriptionMode) {
    let remote = mode == TranscriptionMode::Remote;
    #[cfg(not(test))]
    REMOTE.store(remote, Ordering::Relaxed);
    #[cfg(test)]
    REMOTE.with(|cell| cell.set(remote));
}

/// The paired Remote server as settings last published it, for a listener
/// that starts from published settings (macOS).
static PAIRED: Mutex<Option<RemoteServer>> = Mutex::new(None);

pub(crate) fn set_paired(server: Option<&RemoteServer>) {
    *PAIRED.lock().unwrap_or_else(|error| error.into_inner()) = server.cloned();
}

pub(crate) fn paired() -> Option<RemoteServer> {
    PAIRED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn applied() -> TranscriptionMode {
    if is_remote() {
        TranscriptionMode::Remote
    } else {
        TranscriptionMode::Local
    }
}

pub(crate) fn is_remote() -> bool {
    #[cfg(not(test))]
    return REMOTE.load(Ordering::Relaxed);
    #[cfg(test)]
    {
        REMOTE.with(std::cell::Cell::get)
            || REMOTE_EVERYWHERE.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Refuses a download onto this device while Remote mode is on.
pub(crate) fn ensure_local_downloads() -> color_eyre::Result<()> {
    if is_remote() {
        color_eyre::eyre::bail!(
            "Transcription runs on a remote server, so Hex downloads no speech models here."
        );
    }
    Ok(())
}

/// Remote mode on this thread until the guard drops.
#[cfg(test)]
pub(crate) fn remote_for_test() -> RemoteGuard {
    set(TranscriptionMode::Remote);
    RemoteGuard
}

#[cfg(test)]
pub(crate) struct RemoteGuard;

#[cfg(test)]
impl Drop for RemoteGuard {
    fn drop(&mut self) {
        set(TranscriptionMode::Local);
    }
}

/// Remote mode on every thread of this test's process until the guard drops,
/// for work that runs on threads the test doesn't own, such as a meeting's
/// in-call transcript.
#[cfg(test)]
pub(crate) fn remote_on_every_thread_for_test() -> EverywhereGuard {
    REMOTE_EVERYWHERE.store(true, std::sync::atomic::Ordering::Relaxed);
    EverywhereGuard
}

/// Ends [`remote_on_every_thread_for_test`]'s Remote mode when dropped.
#[cfg(test)]
pub(crate) struct EverywhereGuard;

#[cfg(test)]
impl Drop for EverywhereGuard {
    fn drop(&mut self) {
        REMOTE_EVERYWHERE.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
