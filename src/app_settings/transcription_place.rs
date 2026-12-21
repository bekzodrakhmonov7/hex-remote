//! Where transcription happens: Local or Remote (`GLOSSARY.md`), and on
//! which processor a Local model runs.

use serde::{Deserialize, Serialize};

use super::AppSettings;

/// Where Linux and Windows run the speech model (#856): Auto picks a GPU
/// unless it failed before under its current driver, then the CPU.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionDevice {
    #[default]
    Auto,
    Gpu,
    Cpu,
}

#[cfg(test)]
impl TranscriptionDevice {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Gpu, Self::Cpu];
}

/// Where speech becomes text for every feature (`GLOSSARY.md`): Local runs a
/// downloaded model here; Remote sends audio to a paired Remote server and
/// downloads no model or speech detector here. Missing means Local.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Local,
    Remote,
}

#[cfg(test)]
impl TranscriptionMode {
    pub const ALL: [Self; 2] = [Self::Local, Self::Remote];
}

/// The Remote server this device completed Pairing with: where it is, what
/// it calls itself, and the SHA-256 fingerprint of the certificate every
/// connection must present. The device key that proves this device to the
/// server is a credential, so it lives in its own owner-only file
/// (`remote::credentials`), never in settings.json.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RemoteServer {
    pub address: String,
    pub name: String,
    pub fingerprint: String,
}

impl AppSettings {
    /// Transcription mode is Remote and no Remote server is paired, so
    /// nothing can transcribe and no local model is wanted.
    pub(crate) fn no_server_paired(&self) -> bool {
        self.transcription_mode == TranscriptionMode::Remote && self.remote_server.is_none()
    }

    /// Transcription mode is Remote with a paired Remote server: the
    /// listener transcribes there and needs no model on this device.
    pub(crate) fn transcribes_remotely(&self) -> bool {
        self.transcription_mode == TranscriptionMode::Remote && self.remote_server.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(mode: TranscriptionMode, paired: bool) -> AppSettings {
        AppSettings {
            transcription_mode: mode,
            remote_server: paired.then(|| RemoteServer {
                address: "192.0.2.7:7323".into(),
                name: "Studio".into(),
                fingerprint: "00".repeat(32),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn only_remote_mode_with_a_paired_server_transcribes_remotely() {
        for (mode, paired, remotely, unpaired) in [
            (TranscriptionMode::Local, false, false, false),
            (TranscriptionMode::Local, true, false, false),
            (TranscriptionMode::Remote, false, false, true),
            (TranscriptionMode::Remote, true, true, false),
        ] {
            let settings = with(mode, paired);
            assert_eq!(
                settings.transcribes_remotely(),
                remotely,
                "{mode:?} {paired}"
            );
            assert_eq!(settings.no_server_paired(), unpaired, "{mode:?} {paired}");
        }
    }
}
