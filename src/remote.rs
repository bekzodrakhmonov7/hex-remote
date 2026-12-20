//! Remote transcription (`GLOSSARY.md`, ADR 0001): `hex serve`, the headless
//! Hex that transcribes for its Paired devices, and Pairing from the device
//! (`hex remote pair`). Security-critical: `hex serve` listens beyond this
//! computer, so it answers only Pairing (a short-lived code proven through
//! SPAKE2) and Paired devices' keys, over TLS whose certificate each device
//! pinned at Pairing, and both sides check the protocol version every time.

pub(crate) mod cli;
mod client;
#[cfg(test)]
mod dictation_tests;
pub(crate) mod link;
#[cfg(test)]
mod model_tests;
mod pairing;
mod protocol;
#[cfg(test)]
mod revoke_tests;
mod serve;
mod server_files;
pub(crate) mod server_models;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unreachable_tests;

use color_eyre::eyre::{Result, eyre};

use crate::app_settings::{RemoteServer, TranscriptionMode};
use crate::transcription::engine::TranscriptionEngine;
pub(crate) use client::{Connection, unreachable_failure};
pub(crate) use protocol::{Preparing, ServerModel, ServerModels, Stage};

/// The engine a listener transcribes on in Remote mode, whose every clip the
/// paired Remote server (`server`) transcribes; `None` in Local mode, where
/// the listener loads its own model. Every OS's dictation starts its engine
/// through this, so no feature carries its own remote code.
pub(crate) fn device_engine(
    mode: TranscriptionMode,
    server: Option<&RemoteServer>,
) -> Option<Result<TranscriptionEngine>> {
    (mode == TranscriptionMode::Remote)
        .then(|| connection(server).and_then(TranscriptionEngine::start_remote))
}

/// The paired server and this device's key for it.
pub(crate) fn connection(server: Option<&RemoteServer>) -> Result<Connection> {
    let server = server
        .cloned()
        .ok_or_else(|| eyre!("No Remote server is paired. Pair one with `hex remote pair`."))?;
    let path = client::Credentials::default_path()?;
    let credentials =
        client::Credentials::load_for(&path, &server.fingerprint).ok_or_else(|| {
            eyre!(
                "This device's key for “{}” is missing. Pair again with `hex remote pair`.",
                server.name
            )
        })?;
    Ok(Connection::new(server, credentials, protocol::PROTOCOL_VERSION).saved_at(path))
}

/// Forget: this device stops trusting its paired server. Saves `settings`
/// without the server (its address, name, and pinned fingerprint) through
/// `save`, then removes the device key, so status reads "No server paired"
/// and a Hex already running sends nothing more to it. A failed save leaves
/// the pairing whole. Transcription mode stays as it is; the server lists
/// the device until `hex serve revoke` there.
pub(crate) fn forget(
    settings: &crate::app_settings::AppSettings,
    key_path: &std::path::Path,
    save: impl FnOnce(&crate::app_settings::AppSettings) -> Result<()>,
) -> Result<()> {
    save(&crate::app_settings::AppSettings {
        remote_server: None,
        ..settings.clone()
    })?;
    client::Credentials::forget(key_path)
}

/// This computer's name, for what a server or device calls itself.
pub(crate) fn host_name() -> Option<String> {
    #[cfg(unix)]
    let name = {
        let mut buffer = [0_u8; 256];
        // SAFETY: the buffer is writable for its whole length.
        let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
        (result == 0).then(|| {
            let end = buffer
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(buffer.len());
            String::from_utf8_lossy(&buffer[..end]).into_owned()
        })
    };
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    name.map(|name| name.trim_end_matches(".local").trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// A fresh folder under the temp directory, removed when the test ends.
#[cfg(test)]
pub(crate) struct TempDir(std::path::PathBuf);

#[cfg(test)]
impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "hex-remote-{}-{tag}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
