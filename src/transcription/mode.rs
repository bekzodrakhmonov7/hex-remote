//! The applied Transcription mode, for the code that would download a speech
//! model or the speech detector onto this device. In Remote mode the Remote
//! server owns every model, so nothing here downloads one (`GLOSSARY.md`).

use crate::app_settings::TranscriptionMode;
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
static REMOTE: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static REMOTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Settings › Transcription as this process applied it.
pub(crate) fn set(mode: TranscriptionMode) {
    let remote = mode == TranscriptionMode::Remote;
    #[cfg(not(test))]
    REMOTE.store(remote, Ordering::Relaxed);
    #[cfg(test)]
    REMOTE.with(|cell| cell.set(remote));
}

pub(crate) fn is_remote() -> bool {
    #[cfg(not(test))]
    return REMOTE.load(Ordering::Relaxed);
    #[cfg(test)]
    REMOTE.with(std::cell::Cell::get)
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
