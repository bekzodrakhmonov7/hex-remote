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
    PairStart, PairStarted, Refusal, hex, unhex,
};
use crate::app_settings::RemoteServer;
use crate::net::pinned::{self, Pin};

const PAIR_TIMEOUT: Duration = Duration::from_secs(10);
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);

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
    /// The server doesn't know this device (revoked, or its pairings reset).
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
            Self::Rejected => "the server no longer knows this device; pair again with `hex remote pair`".into(),
        }
    }
}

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

enum Failure {
    Outdated(Outdated),
    Unreachable(String),
    CertificateChanged,
}

/// One request; a protocol mismatch on either side comes back as
/// [`Failure::Outdated`] whatever the status.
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
    let mut headers = vec![
        (PROTOCOL_HEADER, version.to_string()),
        ("Content-Type", "application/json".to_owned()),
    ];
    if let Some(credentials) = credentials {
        headers.push(("Authorization", credentials.authorization()));
    }
    let response = pinned::send(
        address,
        pin,
        &pinned::Request {
            method,
            path,
            headers: &headers,
            body,
            timeout,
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
    if let Some(outdated) = Outdated::between(version, server) {
        return Err(Failure::Outdated(outdated));
    }
    Ok(response)
}
