//! What a Paired device and `hex serve` say to each other over HTTPS. Every
//! request and response carries [`PROTOCOL_HEADER`]; a server that speaks
//! another version answers 426 with its own, so the device can name the
//! side that needs updating ([`Outdated`]) before any audio is sent.

use serde::{Deserialize, Serialize};

/// Bump on any change a device or server of the previous version would
/// misread.
pub(crate) const PROTOCOL_VERSION: u32 = 4;
pub(crate) const PROTOCOL_HEADER: &str = "Hex-Protocol";
/// `Authorization: Hex <device id>.<device key>`.
pub(crate) const AUTHORIZATION_SCHEME: &str = "Hex";
/// Where `hex serve` listens unless told otherwise, and the port an address
/// without one means.
pub(crate) const DEFAULT_PORT: u16 = 7323;

pub(crate) const PAIR_START: &str = "/v1/pair/start";
pub(crate) const PAIR_FINISH: &str = "/v1/pair/finish";
pub(crate) const HEALTH: &str = "/v1/health";
/// A whole dictation clip in, its text out. The body is the clip's 16 kHz
/// mono samples as little-endian 16-bit PCM ([`encode_clip`]).
pub(crate) const TRANSCRIBE: &str = "/v1/transcribe";
/// One chunk of a finished meeting track in, as [`TRANSCRIBE`] carries a
/// clip; its text with segment and word timings out
/// ([`crate::transcription::transcript::Transcript`]). It gives way to
/// dictation from every Paired device: one sent first answers 503
/// [`PREEMPTED`], and the device sends the chunk again.
pub(crate) const TRANSCRIBE_MEETING: &str = "/v1/transcribe/meeting";
/// One piece of an Annotate capture in, as [`TRANSCRIBE`] carries a clip;
/// its text with the model's own word timings out ([`Words`]). It gives way
/// to dictation as [`TRANSCRIBE_MEETING`] does.
pub(crate) const TRANSCRIBE_WORDS: &str = "/v1/transcribe/words";
/// Every request that carries audio.
pub(crate) const CARRIES_AUDIO: [&str; 3] = [TRANSCRIBE, TRANSCRIBE_MEETING, TRANSCRIBE_WORDS];
/// The refusal a meeting chunk or Annotate piece gets when dictation came
/// first.
pub(crate) const PREEMPTED: &str = "preempted";
/// The refusal of a clip while the server has no speech model ready.
pub(crate) const NO_MODEL: &str = "no-model";
/// The refusal of a clip the server's model couldn't transcribe.
pub(crate) const TRANSCRIPTION_FAILED: &str = "transcription-failed";
/// The server's Models and the Server-wide model ([`ServerModels`]); a
/// device asks again while a change is under way to follow its progress.
pub(crate) const MODELS: &str = "/v1/models";
/// Makes the server download and switch to a Model ([`ChooseModel`]). It
/// answers once the change has started; [`MODELS`] reports how it goes.
pub(crate) const CHOOSE_MODEL: &str = "/v1/models/choose";
/// The longest clip `hex serve` takes in one request.
pub(crate) const MAX_CLIP_SECONDS: usize = 15 * 60;
/// A clip's sample rate on the wire, as the engine hears it.
pub(crate) const CLIP_SAMPLE_RATE: usize = 16_000;
pub(crate) const MAX_CLIP_SAMPLES: usize = MAX_CLIP_SECONDS * CLIP_SAMPLE_RATE;
pub(crate) const MAX_CLIP_BYTES: usize = MAX_CLIP_SAMPLES * 2;

/// Which side of a connection runs the older protocol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Outdated {
    Device,
    Server,
}

impl Outdated {
    /// `None` when both speak the same protocol.
    pub(crate) fn between(device: u32, server: u32) -> Option<Self> {
        match device.cmp(&server) {
            std::cmp::Ordering::Less => Some(Self::Device),
            std::cmp::Ordering::Greater => Some(Self::Server),
            std::cmp::Ordering::Equal => None,
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Device => "The server runs a newer Hex. Update Hex on this device to use it.",
            Self::Server => {
                "The server runs an older Hex. Update Hex on the server (the machine running `hex serve`)."
            }
        }
    }
}

/// An address as typed, with [`DEFAULT_PORT`] when it names none.
pub(crate) fn with_port(address: &str) -> String {
    let address = address.trim();
    let has_port = match address.rsplit_once(':') {
        // A bracketed IPv6 address keeps its colons inside the brackets.
        Some((host, port)) => {
            port.parse::<u16>().is_ok() && (!host.contains(':') || host.ends_with(']'))
        }
        None => false,
    };
    if has_port {
        address.to_owned()
    } else if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]:{DEFAULT_PORT}")
    } else {
        format!("{address}:{DEFAULT_PORT}")
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairStart {
    /// The device's SPAKE2 message, hex.
    pub(crate) message: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairStarted {
    pub(crate) session: String,
    /// The server's SPAKE2 message, hex.
    pub(crate) message: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairFinish {
    pub(crate) session: String,
    pub(crate) device_name: String,
    /// The device's proof that it knows the code and saw this certificate.
    pub(crate) proof: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairFinished {
    pub(crate) device_id: String,
    pub(crate) server_name: String,
    /// The server's proof that it knows the code and holds this certificate.
    pub(crate) proof: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Health {
    pub(crate) protocol: u32,
    /// The server's Hex version.
    pub(crate) version: String,
    pub(crate) name: String,
    /// The Server-wide model the engine holds, by id, once it has one.
    pub(crate) model: Option<String>,
}

/// What the server heard in a clip. The server keeps none of it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Transcript {
    pub(crate) text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) language: Option<String>,
    /// The Server-wide model that heard it, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
}

/// What [`TRANSCRIBE_WORDS`] answers: the piece's text and word timings,
/// and the Server-wide model that heard it. The server keeps none of it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Words {
    #[serde(flatten)]
    pub(crate) transcript: crate::transcription::transcript::Transcript,
    /// The Server-wide model that heard it, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
}

/// What [`MODELS`] answers: the Models a Paired device may choose, the
/// Server-wide model, and its change under way.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerModels {
    /// What the server calls itself.
    pub(crate) name: String,
    /// How many Paired devices share the Server-wide model.
    pub(crate) devices: usize,
    /// The Server-wide model, by id, once one is chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selected: Option<String>,
    /// The Server-wide model's language.
    pub(crate) language: String,
    pub(crate) models: Vec<ServerModel>,
    /// The change of Server-wide model under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) preparing: Option<Preparing>,
    /// Why the last change failed, until the next one starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl ServerModels {
    /// The Server-wide model's entry.
    pub(crate) fn selected_model(&self) -> Option<&ServerModel> {
        let selected = self.selected.as_deref()?;
        self.models.iter().find(|model| model.id == selected)
    }
}

/// One Model as the server lists it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerModel {
    pub(crate) id: String,
    pub(crate) name: String,
    /// The download's size, when the model downloads at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bytes: Option<u64>,
    /// Whether its file is already on the server.
    pub(crate) installed: bool,
}

/// The server's step in a change of Server-wide model.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Stage {
    Downloading,
    Verifying,
    Loading,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preparing {
    pub(crate) model: String,
    pub(crate) stage: Stage,
    pub(crate) downloaded_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) total_bytes: Option<u64>,
}

impl Preparing {
    /// How far the download is, from 0 to 1, when its size is known.
    pub(crate) fn fraction(&self) -> Option<f32> {
        let total = self.total_bytes.filter(|total| *total > 0)?;
        Some((self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

/// What [`CHOOSE_MODEL`] carries: a Model id from [`ServerModels`]. The
/// server keeps its language when the model speaks it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChooseModel {
    pub(crate) model: String,
}

/// A clip as [`TRANSCRIBE`] carries it: 16-bit PCM, half the bytes of the
/// engine's floats and the precision speech models read anyway.
pub(crate) fn encode_clip(clip: &[f32]) -> Vec<u8> {
    clip.iter()
        .flat_map(|sample| ((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16).to_le_bytes())
        .collect()
}

/// The engine's samples back from [`encode_clip`]'s bytes; `None` for an odd
/// byte count.
pub(crate) fn decode_clip(bytes: &[u8]) -> Option<Vec<f32>> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes(*pair)) / f32::from(i16::MAX))
            .collect(),
    )
}

/// Every refusal's body.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Refusal {
    pub(crate) error: String,
    pub(crate) message: String,
    /// The server's protocol, on `protocol-mismatch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) protocol: Option<u32>,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_older_side_is_the_one_named() {
        assert_eq!(Outdated::between(1, 2), Some(Outdated::Device));
        assert_eq!(Outdated::between(2, 1), Some(Outdated::Server));
        assert_eq!(Outdated::between(1, 1), None);
        assert!(Outdated::Device.message().contains("this device"));
        assert!(Outdated::Server.message().contains("on the server"));
    }

    #[test]
    fn an_address_without_a_port_gets_the_default_one() {
        assert_eq!(with_port("studio.local"), "studio.local:7323");
        assert_eq!(with_port(" 192.0.2.7:9000 "), "192.0.2.7:9000");
        assert_eq!(with_port("fd00::7"), "[fd00::7]:7323");
        assert_eq!(with_port("[fd00::7]:9000"), "[fd00::7]:9000");
        assert_eq!(with_port("[fd00::7]"), "[fd00::7]:7323");
    }

    #[test]
    fn a_clip_survives_its_trip_as_pcm() {
        let clip = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
        let back = decode_clip(&encode_clip(&clip)).unwrap();
        assert_eq!(back.len(), clip.len());
        for (sent, heard) in clip.iter().zip(&back) {
            assert!(
                (sent.clamp(-1.0, 1.0) - heard).abs() < 1e-4,
                "{sent} became {heard}"
            );
        }
        assert_eq!(decode_clip(&[0, 1, 2]), None);
    }

    #[test]
    fn hex_round_trips_and_refuses_odd_or_foreign_text() {
        assert_eq!(unhex(&hex(&[0, 15, 255])), Some(vec![0, 15, 255]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }
}
