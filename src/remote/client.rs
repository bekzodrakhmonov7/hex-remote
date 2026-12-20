//! The device side: Pairing with a `hex serve`, and asking a paired one how
//! it is, always over the pinned connection (`net::pinned`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use color_eyre::eyre::{Result, WrapErr};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::pairing::{self, Code, Role};
use super::protocol::{
    self, AUTHORIZATION_SCHEME, Health, Outdated, PROTOCOL_HEADER, PairFinish, PairFinished,
    PairStart, PairStarted, Refusal, ServerModels, Transcript, hex, unhex,
};
use crate::app_settings::RemoteServer;
use crate::net::pinned::{self, Pin};

const PAIR_TIMEOUT: Duration = Duration::from_secs(10);
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);
/// How long listing or choosing the server's Models may take.
const MODELS_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the server may take to answer a clip before its own share,
/// covering a queue behind other devices and loading the Server-wide model.
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(60);
/// The server's time per second of audio, as the engine allows a local run.
const TRANSCRIBE_SECONDS_PER_AUDIO_SECOND: u32 = 8;

/// How this device proves itself to its paired server: kept apart from
/// settings.json in an owner-only file, and only good with the server whose
/// certificate has `fingerprint`.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Credentials {
    pub(crate) fingerprint: String,
    pub(crate) device_id: String,
    key: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

impl Credentials {
    /// `<support>/remote-server-key.json`.
    pub(crate) fn default_path() -> Result<PathBuf> {
        Ok(crate::app_paths::support_dir()?.join("remote-server-key.json"))
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            crate::app_paths::create_private_dir(parent)?;
        }
        crate::durable::write_private(path, &serde_json::to_vec(self)?)
            .wrap_err_with(|| format!("couldn't save {}", path.display()))
    }

    /// Removes the saved credentials, if any.
    pub(crate) fn forget(path: &Path) -> Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => {
                Err(error).wrap_err_with(|| format!("couldn't remove {}", path.display()))
            }
        }
    }

    /// The saved credentials for the server pinned at `fingerprint`.
    pub(crate) fn load_for(path: &Path, fingerprint: &str) -> Option<Self> {
        let credentials: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (credentials.fingerprint == fingerprint).then_some(credentials)
    }

    fn authorization(&self) -> String {
        format!("{AUTHORIZATION_SCHEME} {}.{}", self.device_id, self.key)
    }
}

/// A completed Pairing: what settings.json keeps and what the key file keeps.
#[derive(Debug)]
pub(crate) struct Paired {
    pub(crate) server: RemoteServer,
    pub(crate) credentials: Credentials,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairError {
    WrongCode,
    CodeExpired,
    Outdated(Outdated),
    /// The server didn't prove it knows the code: not the server whose code
    /// was typed, or someone in between.
    Unproven,
    Unreachable(String),
    Refused(String),
}

impl std::fmt::Display for PairError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongCode => formatter.write_str(
                "That pairing code is wrong. Check the code `hex serve` printed and try again.",
            ),
            Self::CodeExpired => formatter.write_str(
                "That pairing code expired or was already used. Restart `hex serve` on the server for a new one.",
            ),
            Self::Outdated(outdated) => formatter.write_str(outdated.message()),
            Self::Unproven => formatter.write_str(
                "The server couldn't prove it knows the code, so this device didn't pair with it. Check the address.",
            ),
            Self::Unreachable(reason) => formatter.write_str(reason),
            Self::Refused(reason) => write!(formatter, "The server refused: {reason}"),
        }
    }
}

/// How a paired server answers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ServerState {
    Reachable(Health),
    Unreachable(String),
    Outdated(Outdated),
    /// The server presented another certificate than the pinned one.
    CertificateChanged,
    /// The server doesn't know this device: `hex serve revoke` ended its
    /// Pairing, or the server's pairings were reset.
    Rejected,
}

impl ServerState {
    /// `hex status`'s word for it.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Reachable(_) => "reachable",
            Self::Unreachable(_) => "unreachable",
            Self::Outdated(Outdated::Device) => "update-device",
            Self::Outdated(Outdated::Server) => "update-server",
            Self::CertificateChanged => "certificate-changed",
            Self::Rejected => "not-paired",
        }
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::Reachable(health) => match &health.model {
                Some(model) => format!("reachable, Hex {} with {model}", health.version),
                None => format!("reachable, Hex {}, no model yet", health.version),
            },
            Self::Unreachable(reason) => format!("unreachable ({reason})"),
            Self::Outdated(outdated) => outdated.message().into(),
            Self::CertificateChanged => "its certificate isn't the one this device paired with; pair again only if you reinstalled the server".into(),
            Self::Rejected => UNPAIRED.into(),
        }
    }
}

/// Why a paired server refuses this device, for `hex status`.
const UNPAIRED: &str = "this device is no longer paired with this server; pair again with `hex remote pair`, or forget it with `hex remote forget`";
/// The same, worded as a dictation's failure.
const UNPAIRED_SENTENCE: &str = "This device is no longer paired with the Remote server. Pair again with `hex remote pair`, or forget it with `hex remote forget`.";

/// Why a connection whose server this device forgot sends nothing.
const FORGOTTEN: &str = "This device forgot its Remote server. Pair one with `hex remote pair`.";

/// Pairs with the `hex serve` at `address` using `code`.
pub(crate) fn pair(
    address: &str,
    code: &Code,
    device_name: &str,
    version: u32,
) -> Result<Paired, PairError> {
    let address = protocol::with_port(address);
    let (exchange, message) = pairing::device_start(code);
    let (started, fingerprint): (PairStarted, String) = call(
        &address,
        Pin::Unpinned,
        protocol::PAIR_START,
        &PairStart {
            message: hex(&message),
        },
        version,
    )?;
    let answer = unhex(&started.message).ok_or(PairError::Unproven)?;
    let secret = exchange.finish(&answer).ok_or(PairError::Unproven)?;
    // The second request is pinned to the certificate the proofs bind.
    let (finished, _): (PairFinished, String) = call(
        &address,
        Pin::Fingerprint(&fingerprint),
        protocol::PAIR_FINISH,
        &PairFinish {
            session: started.session,
            device_name: device_name.into(),
            proof: hex(&secret.proof(Role::Device, &fingerprint)),
        },
        version,
    )?;
    let proven = unhex(&finished.proof)
        .is_some_and(|proof| secret.verify(Role::Server, &fingerprint, &proof));
    if !proven {
        return Err(PairError::Unproven);
    }
    let key = secret.device_key(&fingerprint);
    Ok(Paired {
        server: RemoteServer {
            address,
            name: finished.server_name,
            fingerprint: fingerprint.clone(),
        },
        credentials: Credentials {
            fingerprint,
            device_id: finished.device_id,
            key: hex(&key),
        },
    })
}

fn call<T: DeserializeOwned>(
    address: &str,
    pin: Pin<'_>,
    path: &str,
    body: &impl Serialize,
    version: u32,
) -> Result<(T, String), PairError> {
    let body = Zeroizing::new(serde_json::to_vec(body).unwrap_or_default());
    let response = send(
        address,
        pin,
        "POST",
        path,
        &body,
        None,
        version,
        PAIR_TIMEOUT,
    )
    .map_err(|failure| match failure {
        Failure::Outdated(outdated) => PairError::Outdated(outdated),
        Failure::Unreachable(reason) => PairError::Unreachable(reason),
        // A pairing request pins only the certificate it just saw.
        Failure::CertificateChanged => PairError::Unproven,
    })?;
    if response.status != 200 {
        let refusal = serde_json::from_slice::<Refusal>(&response.body).ok();
        return Err(
            match refusal.as_ref().map(|refusal| refusal.error.as_str()) {
                Some("wrong-code") => PairError::WrongCode,
                Some("code-expired") => PairError::CodeExpired,
                _ => PairError::Refused(refusal.map_or_else(
                    || format!("HTTP {}", response.status),
                    |refusal| refusal.message,
                )),
            },
        );
    }
    let value = serde_json::from_slice(&response.body)
        .map_err(|_| PairError::Refused("an answer Hex doesn't understand".into()))?;
    Ok((value, response.fingerprint))
}

/// Asks the paired server whether it answers, speaks this protocol, and
/// still knows this device.
pub(crate) fn check(server: &RemoteServer, credentials: &Credentials, version: u32) -> ServerState {
    let response = match send(
        &server.address,
        Pin::Fingerprint(&server.fingerprint),
        "GET",
        protocol::HEALTH,
        &[],
        Some(credentials),
        version,
        CHECK_TIMEOUT,
    ) {
        Ok(response) => response,
        Err(Failure::Outdated(outdated)) => return ServerState::Outdated(outdated),
        Err(Failure::Unreachable(reason)) => return ServerState::Unreachable(reason),
        Err(Failure::CertificateChanged) => return ServerState::CertificateChanged,
    };
    match response.status {
        200 => serde_json::from_slice(&response.body).map_or_else(
            |_| ServerState::Unreachable("it answered something Hex doesn't understand".into()),
            ServerState::Reachable,
        ),
        401 => ServerState::Rejected,
        status => ServerState::Unreachable(format!("it answered HTTP {status}")),
    }
}

/// What the server heard in one clip.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ServerTranscript {
    pub(crate) text: String,
    pub(crate) language: Option<String>,
    pub(crate) model: Option<crate::transcription::models::TranscriptionModelId>,
}

/// What the server made of audio that gives way to dictation: a meeting
/// chunk or an Annotate piece.
#[derive(Debug)]
pub(crate) enum Background<T> {
    /// Its text with segment and word timings.
    Heard(T),
    /// Dictation came first; send it again.
    Preempted,
    /// The server couldn't transcribe this audio; later audio may go through.
    Failed(String),
}

impl<T> Background<T> {
    /// What was heard, as `heard` reads it.
    fn map<U>(self, heard: impl FnOnce(T) -> U) -> Background<U> {
        match self {
            Self::Heard(value) => Background::Heard(heard(value)),
            Self::Preempted => Background::Preempted,
            Self::Failed(reason) => Background::Failed(reason),
        }
    }
}

/// What the server made of one meeting chunk.
pub(crate) type MeetingChunk = Background<crate::transcription::transcript::Transcript>;

/// What the server heard in one Annotate piece, and with which model.
#[derive(Debug)]
pub(crate) struct HeardWords {
    pub(crate) transcript: crate::transcription::transcript::Transcript,
    pub(crate) model: Option<crate::transcription::models::TranscriptionModelId>,
}

/// How a clip's failure reads when the server didn't answer:
/// `The Remote server “<name>” is unreachable: <reason>`.
const UNREACHABLE_START: &str = "The Remote server “";
const UNREACHABLE_MIDDLE: &str = "” is unreachable: ";

/// Whether a dictation failed because the paired server didn't answer, so
/// its clip is held for Retry.
pub(crate) fn unreachable_failure(message: &str) -> bool {
    message.starts_with(UNREACHABLE_START) && message.contains(UNREACHABLE_MIDDLE)
}

/// Why the server didn't transcribe a clip, worded for the person dictating.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Nothing answered: the clip may go through once the server is back.
    Unreachable(String),
    /// The server answered and refused, or isn't the one this device paired.
    Answered(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(message) | Self::Answered(message) => formatter.write_str(message),
        }
    }
}

/// This device's way to its paired server: the server it pinned at Pairing
/// and the key that proves this device.
#[derive(Clone, Debug)]
pub(crate) struct Connection {
    server: RemoteServer,
    credentials: Credentials,
    protocol: u32,
    /// Where the credentials are saved: once `hex remote forget` removes
    /// them, a Hex already running sends nothing more to the server.
    saved_at: Option<PathBuf>,
}

impl Connection {
    pub(crate) fn new(server: RemoteServer, credentials: Credentials, protocol: u32) -> Self {
        Self {
            server,
            credentials,
            protocol,
            saved_at: None,
        }
    }

    /// This connection, ended as soon as its credentials are no longer
    /// saved at `path`.
    pub(crate) fn saved_at(self, path: PathBuf) -> Self {
        Self {
            saved_at: Some(path),
            ..self
        }
    }

    /// Refuses once this device forgot the server.
    fn still_paired(&self) -> Result<(), Refused> {
        match &self.saved_at {
            Some(path) if Credentials::load_for(path, &self.server.fingerprint).is_none() => {
                Err(Refused::Answered(FORGOTTEN.into()))
            }
            _ => Ok(()),
        }
    }

    /// Sends a whole 16 kHz clip and waits for its text. Every failure is
    /// this clip's error, worded for the person dictating; nothing is
    /// retried elsewhere and nothing is written down.
    pub(crate) fn transcribe(&self, clip: &[f32]) -> Result<ServerTranscript, Refused> {
        let response = self.send_clip(protocol::TRANSCRIBE, clip)?;
        let transcript: Transcript = answer(&response)?;
        Ok(ServerTranscript {
            text: transcript.text,
            language: transcript.language,
            model: transcript.model.and_then(|model| model.parse().ok()),
        })
    }

    /// Sends one 16 kHz chunk of a meeting track and waits for what the
    /// server made of it ([`Self::in_background`]).
    pub(crate) fn transcribe_meeting(&self, chunk: &[f32]) -> Result<MeetingChunk, Refused> {
        self.in_background(protocol::TRANSCRIBE_MEETING, chunk)
    }

    /// Sends one 16 kHz piece of an Annotate capture and waits for its
    /// words and the Server-wide model that heard them
    /// ([`Self::in_background`]).
    pub(crate) fn transcribe_words(
        &self,
        piece: &[f32],
    ) -> Result<Background<HeardWords>, Refused> {
        let heard = self.in_background::<protocol::Words>(protocol::TRANSCRIBE_WORDS, piece)?;
        Ok(heard.map(|words| HeardWords {
            transcript: words.transcript,
            model: words.model.and_then(|model| model.parse().ok()),
        }))
    }

    /// Sends `audio` to `path`, where it gives way to dictation, and waits
    /// for what the server made of it. A server with no model ready yet
    /// counts as one that didn't answer, so the audio waits for it; any
    /// other refusal (a revoked device, a protocol mismatch) holds for all
    /// audio. Nothing is written down on either side.
    fn in_background<T: DeserializeOwned>(
        &self,
        path: &str,
        audio: &[f32],
    ) -> Result<Background<T>, Refused> {
        let response = self.send_clip(path, audio)?;
        let refusal = (response.status != 200)
            .then(|| serde_json::from_slice::<Refusal>(&response.body).ok())
            .flatten();
        match refusal {
            Some(refusal) if refusal.error == protocol::PREEMPTED => Ok(Background::Preempted),
            Some(refusal) if refusal.error == protocol::NO_MODEL => {
                Err(self.unreachable(&refusal.message))
            }
            Some(refusal) if refusal.error == protocol::TRANSCRIPTION_FAILED => {
                Ok(Background::Failed(refusal.message))
            }
            _ => answer(&response).map(Background::Heard),
        }
    }

    /// POSTs `clip` to `path` as 16-bit PCM, allowing the server time in
    /// proportion to its length.
    fn send_clip(&self, path: &str, clip: &[f32]) -> Result<pinned::Response, Refused> {
        if clip.len() > protocol::MAX_CLIP_SAMPLES {
            return Err(Refused::Answered(format!(
                "The clip is longer than the {} minutes a Remote server takes at once.",
                protocol::MAX_CLIP_SECONDS / 60
            )));
        }
        self.still_paired()?;
        let body = Zeroizing::new(protocol::encode_clip(clip));
        let audio = Duration::from_secs_f64(clip.len() as f64 / protocol::CLIP_SAMPLE_RATE as f64);
        send_as(
            &self.server.address,
            Pin::Fingerprint(&self.server.fingerprint),
            Call {
                method: "POST",
                path,
                body: &body,
                content_type: "application/octet-stream",
                credentials: Some(&self.credentials),
                version: self.protocol,
                timeout: TRANSCRIBE_TIMEOUT + audio * TRANSCRIBE_SECONDS_PER_AUDIO_SECOND,
            },
        )
        .map_err(|failure| self.refused(failure))
    }

    /// The server's Models, the Server-wide model, and its change under way.
    pub(crate) fn models(&self) -> Result<ServerModels, Refused> {
        self.json("GET", protocol::MODELS, &[])
    }

    /// Asks the server to download and switch to `model` for every Paired
    /// device. Answers once the change has started, with the list then.
    pub(crate) fn choose_model(&self, model: &str) -> Result<ServerModels, Refused> {
        let body = serde_json::to_vec(&protocol::ChooseModel {
            model: model.to_owned(),
        })
        .unwrap_or_default();
        self.json("POST", protocol::CHOOSE_MODEL, &body)
    }

    fn json<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> Result<T, Refused> {
        self.still_paired()?;
        let response = send(
            &self.server.address,
            Pin::Fingerprint(&self.server.fingerprint),
            method,
            path,
            body,
            Some(&self.credentials),
            self.protocol,
            MODELS_TIMEOUT,
        )
        .map_err(|failure| self.refused(failure))?;
        answer(&response)
    }

    /// A request's failure, worded for the person.
    fn refused(&self, failure: Failure) -> Refused {
        match failure {
            Failure::Outdated(outdated) => Refused::Answered(outdated.message().to_owned()),
            Failure::Unreachable(reason) => self.unreachable(&reason),
            Failure::CertificateChanged => {
                Refused::Answered(ServerState::CertificateChanged.message())
            }
        }
    }

    /// `The Remote server “<name>” is unreachable: <reason>`.
    fn unreachable(&self, reason: &str) -> Refused {
        Refused::Unreachable(format!(
            "{UNREACHABLE_START}{}{UNREACHABLE_MIDDLE}{reason}",
            self.server.name
        ))
    }

    /// Asks the server how it is, as [`check`] does.
    pub(crate) fn check(&self) -> ServerState {
        if self.still_paired().is_err() {
            return ServerState::Rejected;
        }
        check(&self.server, &self.credentials, self.protocol)
    }
}

/// A paired server's answer as `T`, or its refusal worded for the person.
fn answer<T: DeserializeOwned>(response: &pinned::Response) -> Result<T, Refused> {
    match response.status {
        200 => serde_json::from_slice(&response.body).map_err(|_| {
            Refused::Answered("The Remote server answered something Hex doesn't understand.".into())
        }),
        401 => Err(Refused::Answered(UNPAIRED_SENTENCE.into())),
        status => Err(Refused::Answered(
            serde_json::from_slice::<Refusal>(&response.body).map_or_else(
                |_| format!("The Remote server answered HTTP {status}."),
                |refusal| refusal.message,
            ),
        )),
    }
}

enum Failure {
    Outdated(Outdated),
    Unreachable(String),
    CertificateChanged,
}

/// One request's parts besides where it goes.
struct Call<'a> {
    method: &'a str,
    path: &'a str,
    body: &'a [u8],
    content_type: &'a str,
    credentials: Option<&'a Credentials>,
    version: u32,
    timeout: Duration,
}

/// One JSON request; see [`send_as`].
#[allow(clippy::too_many_arguments)]
fn send(
    address: &str,
    pin: Pin<'_>,
    method: &str,
    path: &str,
    body: &[u8],
    credentials: Option<&Credentials>,
    version: u32,
    timeout: Duration,
) -> Result<pinned::Response, Failure> {
    send_as(
        address,
        pin,
        Call {
            method,
            path,
            body,
            content_type: "application/json",
            credentials,
            version,
            timeout,
        },
    )
}

/// One request; a protocol mismatch on either side comes back as
/// [`Failure::Outdated`] whatever the status.
fn send_as(address: &str, pin: Pin<'_>, call: Call<'_>) -> Result<pinned::Response, Failure> {
    let mut headers = vec![
        (PROTOCOL_HEADER, call.version.to_string()),
        ("Content-Type", call.content_type.to_owned()),
    ];
    if let Some(credentials) = call.credentials {
        headers.push(("Authorization", credentials.authorization()));
    }
    let response = pinned::send(
        address,
        pin,
        &pinned::Request {
            method: call.method,
            path: call.path,
            headers: &headers,
            body: call.body,
            timeout: call.timeout,
        },
    )
    .map_err(|error| match error {
        pinned::Error::CertificateChanged => Failure::CertificateChanged,
        error => Failure::Unreachable(error.to_string()),
    })?;
    // Every `hex serve` names its protocol; anything else isn't one.
    let Some(server) = response
        .header(PROTOCOL_HEADER)
        .and_then(|value| value.parse().ok())
    else {
        return Err(Failure::Unreachable(format!(
            "{address} isn't a Hex server"
        )));
    };
    if let Some(outdated) = Outdated::between(call.version, server) {
        return Err(Failure::Outdated(outdated));
    }
    Ok(response)
}
