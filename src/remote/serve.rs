//! `hex serve`'s HTTPS server: Pairing with a time-limited code, then only
//! requests carrying a Paired device's key. A new server, separate from the
//! loopback-only local API; it is the one Hex component that listens beyond
//! this computer, so everything but Pairing needs a device key, and every
//! request first states its protocol version.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, WrapErr};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde::Serialize;

use super::pairing::{self, Code, Role, Secret};
use super::protocol::{
    self, AUTHORIZATION_SCHEME, ChooseModel, Health, PROTOCOL_HEADER, PairFinish, PairFinished,
    PairStart, PairStarted, Refusal, Transcript, Words, hex, unhex,
};
use super::server_files::{Devices, Identity};
use super::server_models::{Catalog, Models, Unchosen};
use crate::transcription::engine::{HeldModel, TranscriptionEngine};
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::transcript::Transcript as TimedTranscript;

/// How long a printed pairing code works.
pub(crate) const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// How long a device has between starting and finishing Pairing.
const SESSION_LIFETIME: Duration = Duration::from_secs(60);
const MAX_SESSIONS: usize = 8;
const MAX_CONNECTIONS: usize = 32;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a whole request may take to arrive, handshake included, so a
/// client trickling bytes can't hold a connection slot.
const REQUEST_DEADLINE: Duration = Duration::from_secs(15);
/// How long a Paired device's clip may take to arrive.
const CLIP_DEADLINE: Duration = Duration::from_secs(120);
const ACCEPT_POLL: Duration = Duration::from_millis(50);
const MAX_DEVICE_NAME_CHARS: usize = 64;

pub(crate) struct ServeConfig {
    pub(crate) bind: SocketAddr,
    /// What Paired devices call this server.
    pub(crate) name: String,
    /// Where the certificate and Paired devices live.
    pub(crate) dir: PathBuf,
    pub(crate) code_lifetime: Duration,
    /// [`protocol::PROTOCOL_VERSION`] except in tests of a mismatch.
    pub(crate) protocol: u32,
    /// Where the Models a device may choose come from and download to.
    pub(crate) catalog: Arc<dyn Catalog>,
}

/// A running `hex serve`. Dropping it stops listening.
pub(crate) struct Server {
    address: SocketAddr,
    fingerprint: String,
    code: Option<Code>,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// The Server-wide model's one owner, for as long as the server runs.
    _engine: Arc<TranscriptionEngine>,
}

struct State {
    name: String,
    protocol: u32,
    fingerprint: String,
    tls: Arc<ServerConfig>,
    devices: Devices,
    pairing: Mutex<Pairing>,
    engine: Arc<TranscriptionEngine>,
    /// The Server-wide model and its change under way: a clip still asks
    /// for it after a failed load leaves the engine holding none, so the
    /// engine retries the load rather than the server refusing until a
    /// restart.
    models: Models,
}

struct Pairing {
    code: Option<ActiveCode>,
    sessions: Vec<Session>,
}

struct ActiveCode {
    code: Code,
    expires: Instant,
    failures: u32,
}

struct Session {
    id: String,
    secret: Secret,
    started: Instant,
}

impl Server {
    /// Loads or makes the certificate, starts listening on `config.bind`,
    /// and opens one pairing code ([`Self::pairing_code`]).
    pub(crate) fn start(config: ServeConfig, engine: TranscriptionEngine) -> Result<Self> {
        let identity = Identity::load_or_create(&config.dir)?;
        let devices = Devices::load(&config.dir)?;
        let tls = ServerConfig::builder_with_provider(crate::net::pinned::provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .wrap_err("couldn't set up TLS")?
            .with_no_client_auth()
            .with_single_cert(vec![identity.certificate.clone()], identity.key)
            .wrap_err("couldn't use the server certificate")?;
        let listener = TcpListener::bind(config.bind)
            .wrap_err_with(|| format!("couldn't listen on {}", config.bind))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let code = Code::generate();
        let engine = Arc::new(engine);
        let state = Arc::new(State {
            name: config.name,
            protocol: config.protocol,
            fingerprint: identity.fingerprint.clone(),
            tls: Arc::new(tls),
            devices,
            pairing: Mutex::new(Pairing {
                code: Some(ActiveCode {
                    code: code.clone(),
                    expires: Instant::now() + config.code_lifetime,
                    failures: 0,
                }),
                sessions: Vec::new(),
            }),
            models: Models::new(config.catalog, engine.clone()),
            engine: engine.clone(),
        });
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("hex-serve".into()).spawn({
            let shutdown = shutdown.clone();
            move || accept(&listener, &state, &shutdown)
        })?;
        Ok(Self {
            address,
            fingerprint: identity.fingerprint,
            code: Some(code),
            shutdown,
            thread: Some(thread),
            _engine: engine,
        })
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The code opened at start; it works once, until it expires or too
    /// many wrong tries retire it.
    pub(crate) fn pairing_code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// Runs until `stop` is set.
    pub(crate) fn wait(&self, stop: &AtomicBool) {
        while !stop.load(Ordering::Acquire) {
            thread::sleep(ACCEPT_POLL);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn accept(listener: &TcpListener, state: &Arc<State>, shutdown: &AtomicBool) {
    let open = Arc::new(AtomicUsize::new(0));
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let Some(slot) = Slot::take(&open) else {
                    continue;
                };
                let state = state.clone();
                // A thread that can't start drops its slot with the closure.
                let _ = thread::Builder::new()
                    .name("hex-serve-connection".into())
                    .spawn(move || {
                        let _slot = slot;
                        serve_connection(stream, &state);
                    });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
            }
            Err(error) => {
                tracing::debug!(%error, "hex serve couldn't accept a connection");
                thread::sleep(ACCEPT_POLL);
            }
        }
    }
}

/// One of [`MAX_CONNECTIONS`], given back when dropped, panic or not.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Self> {
        if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self(open.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn serve_connection(stream: TcpStream, state: &State) {
    let configured = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(IO_TIMEOUT)))
        .and_then(|()| stream.set_write_timeout(Some(IO_TIMEOUT)));
    if configured.is_err() {
        return;
    }
    let Ok(connection) = ServerConnection::new(state.tls.clone()) else {
        return;
    };
    let mut tls = StreamOwned::new(connection, stream);
    let response = match read_request(&mut tls, Instant::now(), |head| allowance(state, head)) {
        Ok(request) => route(state, &request),
        // The handshake failed (a device that pinned another certificate)
        // or the connection broke: nothing to answer.
        Err(ReadError::Io) => return,
        Err(ReadError::Invalid) => Reply::refuse(400, "bad-request", "That isn't a valid request."),
    };
    let _ = write_response(&mut tls, &response, state.protocol);
    tls.conn.send_close_notify();
    let _ = tls.flush();
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

enum ReadError {
    Io,
    Invalid,
}

/// How much body a request may carry, and by when it must have arrived.
struct Allowance {
    bytes: usize,
    deadline: Duration,
}

/// A Paired device's clip may be large and slow to arrive; anything else,
/// including every request without a device key, is small and quick, so a
/// stranger can't make the server read a clip's worth.
fn allowance(state: &State, head: &Request) -> Allowance {
    let carries_clip = protocol::CARRIES_AUDIO.contains(&head.path.as_str());
    if head.method == "POST" && carries_clip && authenticated(state, head) {
        Allowance {
            bytes: protocol::MAX_CLIP_BYTES,
            deadline: CLIP_DEADLINE,
        }
    } else {
        Allowance {
            bytes: MAX_BODY_BYTES,
            deadline: REQUEST_DEADLINE,
        }
    }
}

/// Reads one request begun at `started`: its head within
/// [`REQUEST_DEADLINE`], then the body the head's [`Allowance`] permits.
fn read_request(
    stream: &mut impl Read,
    started: Instant,
    allowance: impl FnOnce(&Request) -> Allowance,
) -> Result<Request, ReadError> {
    let mut deadline = started + REQUEST_DEADLINE;
    let mut read = |buffer: &mut [u8], deadline: Instant| {
        if Instant::now() >= deadline {
            return Err(ReadError::Io);
        }
        match stream.read(buffer) {
            Ok(0) | Err(_) => Err(ReadError::Io),
            Ok(read) => Ok(read),
        }
    };
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    let end = loop {
        if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        if raw.len() > MAX_HEADER_BYTES {
            return Err(ReadError::Invalid);
        }
        let count = read(&mut buffer, deadline)?;
        raw.extend_from_slice(&buffer[..count]);
    };
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| ReadError::Invalid)?;
    let mut lines = head.split("\r\n");
    let mut start = lines.next().ok_or(ReadError::Invalid)?.split(' ');
    let (Some(method), Some(path)) = (start.next(), start.next()) else {
        return Err(ReadError::Invalid);
    };
    let headers: Vec<(String, String)> = lines
        .map(|line| {
            line.split_once(':')
                .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
                .ok_or(ReadError::Invalid)
        })
        .collect::<Result<_, _>>()?;
    let mut request = Request {
        method: method.to_owned(),
        path: path.to_owned(),
        headers,
        body: raw[end + 4..].to_vec(),
    };
    let length = match request.header("content-length") {
        Some(length) => length.parse::<usize>().map_err(|_| ReadError::Invalid)?,
        None => 0,
    };
    let allowed = allowance(&request);
    if length > allowed.bytes || request.body.len() > length {
        return Err(ReadError::Invalid);
    }
    deadline = started + allowed.deadline;
    request.body.reserve_exact(length - request.body.len());
    while request.body.len() < length {
        let wanted = (length - request.body.len()).min(buffer.len());
        let count = read(&mut buffer[..wanted], deadline)?;
        request.body.extend_from_slice(&buffer[..count]);
    }
    Ok(request)
}

struct Reply {
    status: u16,
    body: Vec<u8>,
}

impl Reply {
    fn json(value: &impl Serialize) -> Self {
        Self {
            status: 200,
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }

    fn refuse(status: u16, error: &str, message: &str) -> Self {
        Self::refusal(
            status,
            Refusal {
                error: error.into(),
                message: message.into(),
                protocol: None,
            },
        )
    }

    fn refusal(status: u16, refusal: Refusal) -> Self {
        Self {
            status,
            body: serde_json::to_vec(&refusal).unwrap_or_default(),
        }
    }
}

fn write_response(stream: &mut impl Write, reply: &Reply, protocol: u32) -> std::io::Result<()> {
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        410 => "Gone",
        426 => "Upgrade Required",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\n{PROTOCOL_HEADER}: {protocol}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reply.status,
        reply.body.len()
    )?;
    stream.write_all(&reply.body)
}

fn route(state: &State, request: &Request) -> Reply {
    // A request without a version predates versioning.
    let protocol = request
        .header(PROTOCOL_HEADER)
        .map_or(Some(0), |version| version.parse::<u32>().ok());
    let Some(protocol) = protocol else {
        return Reply::refuse(400, "bad-request", "The protocol version isn't a number.");
    };
    if let Some(outdated) = protocol::Outdated::between(protocol, state.protocol) {
        return Reply::refusal(
            426,
            Refusal {
                error: "protocol-mismatch".into(),
                message: outdated.message().into(),
                protocol: Some(state.protocol),
            },
        );
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("POST", protocol::PAIR_START) => pair_start(state, &request.body),
        ("POST", protocol::PAIR_FINISH) => pair_finish(state, &request.body),
        _ if !authenticated(state, request) => Reply::refuse(
            401,
            "unauthorized",
            "This device isn't paired with this server, or its pairing was revoked.",
        ),
        ("GET", protocol::HEALTH) => Reply::json(&Health {
            protocol: state.protocol,
            version: crate::VERSION.into(),
            name: state.name.clone(),
            model: state
                .engine
                .held_selection()
                .map(|selection| selection.model.as_str().to_owned()),
        }),
        ("POST", protocol::TRANSCRIBE) => transcribe(state, &request.body),
        ("POST", protocol::TRANSCRIBE_MEETING) => transcribe_meeting(state, &request.body),
        ("POST", protocol::TRANSCRIBE_WORDS) => transcribe_words(state, &request.body),
        ("GET", protocol::MODELS) => models(state),
        ("POST", protocol::CHOOSE_MODEL) => choose_model(state, &request.body),
        _ => Reply::refuse(404, "not-found", "No such request."),
    }
}

/// A clip's samples and the Server-wide model to hear it with, or the
/// refusal.
fn clip_and_model(state: &State, body: &[u8]) -> Result<(Vec<f32>, TranscriptionSelection), Reply> {
    let Some(clip) = protocol::decode_clip(body) else {
        return Err(Reply::refuse(
            400,
            "bad-request",
            "That isn't a 16-bit audio clip.",
        ));
    };
    let Some(selection) = state
        .engine
        .held_selection()
        .or_else(|| state.models.served())
    else {
        return Err(Reply::refuse(
            503,
            protocol::NO_MODEL,
            "The Remote server has no speech model ready yet.",
        ));
    };
    Ok((clip, selection))
}

/// Transcribes one clip with the Server-wide model, in memory: the clip and
/// its text live only as long as this request, and neither is logged.
fn transcribe(state: &State, body: &[u8]) -> Reply {
    let (clip, selection) = match clip_and_model(state, body) {
        Ok(clip_and_model) => clip_and_model,
        Err(refusal) => return refusal,
    };
    let samples = clip.len();
    let started = Instant::now();
    let pending = state.engine.foreground(
        clip,
        Box::new(move |model, clip| {
            // A clip never switches the Server-wide model.
            let held = crate::transcription::engine::held(model, &selection)
                .ok_or_else(|| "the server's speech model changed".to_string())?;
            crate::transcription::engine::transcribe_clip(held, clip)
                .map(crate::transcription::Heard::from)
                .map_err(|error| format!("{error:#}"))
        }),
    );
    let heard = match pending {
        Ok(pending) => pending.wait(),
        Err(error) => Err(format!("{error:#}")),
    };
    match heard {
        Ok(heard) => {
            tracing::info!(
                audio_ms = samples / 16,
                finish_ms = started.elapsed().as_millis() as u64,
                "hex serve transcribed a clip"
            );
            Reply::json(&Transcript {
                text: heard.text,
                language: heard.language,
                model: heard.model.map(|model| model.as_str().to_owned()),
            })
        }
        Err(reason) => {
            tracing::warn!(%reason, "hex serve couldn't transcribe a clip");
            Reply::refuse(
                500,
                protocol::TRANSCRIPTION_FAILED,
                &format!("The Remote server couldn't transcribe the clip: {reason}"),
            )
        }
    }
}

/// Transcribes one meeting chunk with the Server-wide model, in memory, as
/// background work ([`in_background`]).
fn transcribe_meeting(state: &State, body: &[u8]) -> Reply {
    let heard = in_background(state, body, "meeting audio", |model, clip| {
        model
            .transcribe_segments(clip)
            .map_err(|error| format!("{error:#}"))
    });
    match heard {
        Ok((transcript, _)) => Reply::json(&transcript),
        Err(refusal) => refusal,
    }
}

/// Transcribes one piece of an Annotate capture with the Server-wide model
/// and its own word timings, in memory, as background work
/// ([`in_background`]).
fn transcribe_words(state: &State, body: &[u8]) -> Reply {
    let heard = in_background(
        state,
        body,
        "Annotate audio",
        crate::transcription::engine::transcribe_clip_timed,
    );
    match heard {
        Ok((transcript, selection)) => Reply::json(&Words {
            transcript,
            model: Some(selection.model.as_str().to_owned()),
        }),
        Err(refusal) => refusal,
    }
}

/// Transcribes `body`'s clip with `hear` on the Server-wide model, in
/// memory, as background work: dictation from any Paired device sent before
/// it runs comes first, and the clip is refused as [`protocol::PREEMPTED`]
/// for its device to send again. Answers its timed text and the model that
/// heard it, or the refusal, which names the `audio` it was.
fn in_background(
    state: &State,
    body: &[u8],
    audio: &'static str,
    hear: fn(&mut HeldModel, Vec<f32>) -> Result<TimedTranscript, String>,
) -> Result<(TimedTranscript, TranscriptionSelection), Reply> {
    let (clip, selection) = clip_and_model(state, body)?;
    let samples = clip.len();
    let started = Instant::now();
    let held_selection = selection.clone();
    let answer = state
        .engine
        .background_clip(
            clip,
            Box::new(move |model, clip| {
                let held = crate::transcription::engine::held(model, &held_selection)
                    .ok_or_else(|| "the server's speech model changed".to_string())?;
                crate::transcription::background_priority::at_background_priority(|| {
                    hear(held, clip)
                })
            }),
        )
        .map_err(|error| format!("{error:#}"))
        .and_then(|answer| {
            answer
                .recv()
                .map_err(|_| "the transcription engine stopped".to_string())
        });
    match answer {
        Ok(Some(Ok(transcript))) => {
            tracing::info!(
                audio_ms = samples / 16,
                finish_ms = started.elapsed().as_millis() as u64,
                audio,
                "hex serve transcribed audio that gives way to dictation"
            );
            Ok((transcript, selection))
        }
        Ok(None) => Err(Reply::refuse(
            503,
            protocol::PREEMPTED,
            "Dictation came first; send the audio again.",
        )),
        Ok(Some(Err(reason))) | Err(reason) => {
            tracing::warn!(%reason, audio, "hex serve couldn't transcribe audio that gives way to dictation");
            Err(Reply::refuse(
                500,
                protocol::TRANSCRIPTION_FAILED,
                &format!("The Remote server couldn't transcribe the {audio}: {reason}"),
            ))
        }
    }
}

/// The Models, the Server-wide model, and how many Paired devices share it.
fn models(state: &State) -> Reply {
    let devices = state.devices.list().map_or(0, |devices| devices.len());
    Reply::json(&state.models.list(&state.name, devices))
}

/// Starts changing the Server-wide model for every Paired device.
fn choose_model(state: &State, body: &[u8]) -> Reply {
    let Ok(choice) = serde_json::from_slice::<ChooseModel>(body) else {
        return Reply::refuse(400, "bad-request", "That isn't a model choice.");
    };
    match state.models.choose(&choice.model) {
        Ok(()) => models(state),
        Err(Unchosen::UnknownModel) => Reply::refuse(
            404,
            "unknown-model",
            "The Remote server doesn't offer that model.",
        ),
    }
}

fn authenticated(state: &State, request: &Request) -> bool {
    let Some(credentials) = request
        .header("authorization")
        .and_then(|value| value.strip_prefix(AUTHORIZATION_SCHEME))
        .and_then(|value| value.strip_prefix(' '))
    else {
        return false;
    };
    let Some((id, key)) = credentials.split_once('.') else {
        return false;
    };
    let Some(key) = unhex(key) else {
        return false;
    };
    state.devices.authenticate(id, &key).is_some()
}

fn expired_code() -> Reply {
    Reply::refuse(
        410,
        "code-expired",
        "That pairing code expired or was used. Restart `hex serve` on the server for a new one.",
    )
}

fn not_a_pairing_request() -> Reply {
    Reply::refuse(400, "bad-request", "That isn't a pairing request.")
}

fn pair_start(state: &State, body: &[u8]) -> Reply {
    let Ok(start) = serde_json::from_slice::<PairStart>(body) else {
        return not_a_pairing_request();
    };
    let Some(message) = unhex(&start.message) else {
        return not_a_pairing_request();
    };
    let mut pairing = lock(&state.pairing);
    let now = Instant::now();
    let Some(code) = pairing.live_code(now) else {
        return expired_code();
    };
    let Some((secret, answer)) = pairing::server_answer(code, &message) else {
        return not_a_pairing_request();
    };
    let mut id = [0_u8; 16];
    if getrandom::fill(&mut id).is_err() {
        return Reply::refuse(500, "internal", "The server has no secure random source.");
    }
    let id = hex(&id);
    pairing
        .sessions
        .retain(|session| now.duration_since(session.started) < SESSION_LIFETIME);
    if pairing.sessions.len() >= MAX_SESSIONS {
        pairing.sessions.remove(0);
    }
    pairing.sessions.push(Session {
        id: id.clone(),
        secret,
        started: now,
    });
    Reply::json(&PairStarted {
        session: id,
        message: hex(&answer),
    })
}

fn pair_finish(state: &State, body: &[u8]) -> Reply {
    let Ok(finish) = serde_json::from_slice::<PairFinish>(body) else {
        return not_a_pairing_request();
    };
    let name = finish.device_name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_DEVICE_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Reply::refuse(400, "bad-request", "The device name isn't usable.");
    }
    let mut pairing = lock(&state.pairing);
    let now = Instant::now();
    let Some(position) = pairing.sessions.iter().position(|session| {
        session.id == finish.session && now.duration_since(session.started) < SESSION_LIFETIME
    }) else {
        return expired_code();
    };
    let session = pairing.sessions.remove(position);
    if pairing.live_code(now).is_none() {
        return expired_code();
    }
    let proven = unhex(&finish.proof).is_some_and(|proof| {
        session
            .secret
            .verify(Role::Device, &state.fingerprint, &proof)
    });
    if !proven {
        pairing.fail();
        return Reply::refuse(403, "wrong-code", "That pairing code is wrong.");
    }
    let key = session.secret.device_key(&state.fingerprint);
    let device_id = match state.devices.add(name, &key) {
        Ok(id) => id,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "hex serve couldn't save a paired device");
            return Reply::refuse(500, "internal", "The server couldn't save the pairing.");
        }
    };
    // One code pairs one device.
    pairing.code = None;
    pairing.sessions.clear();
    tracing::info!(device = %device_id, "hex serve paired a device");
    Reply::json(&PairFinished {
        device_id,
        server_name: state.name.clone(),
        proof: hex(&session.secret.proof(Role::Server, &state.fingerprint)),
    })
}

impl Pairing {
    fn live_code(&self, now: Instant) -> Option<&Code> {
        self.code
            .as_ref()
            .filter(|code| now < code.expires && code.failures < pairing::MAX_FAILURES)
            .map(|code| &code.code)
    }

    /// Counts a wrong proof; enough of them retire the code.
    fn fail(&mut self) {
        if let Some(code) = &mut self.code {
            code.failures += 1;
            if code.failures >= pairing::MAX_FAILURES {
                self.code = None;
                self.sessions.clear();
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
