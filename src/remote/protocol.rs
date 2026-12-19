//! What a Paired device and `hex serve` say to each other over HTTPS. Every
//! request and response carries [`PROTOCOL_HEADER`]; a server that speaks
//! another version answers 426 with its own, so the device can name the
//! side that needs updating ([`Outdated`]) before any audio is sent.

use serde::{Deserialize, Serialize};

/// Bump on any change a device or server of the previous version would
/// misread.
pub(crate) const PROTOCOL_VERSION: u32 = 1;
pub(crate) const PROTOCOL_HEADER: &str = "Hex-Protocol";
/// `Authorization: Hex <device id>.<device key>`.
pub(crate) const AUTHORIZATION_SCHEME: &str = "Hex";
/// Where `hex serve` listens unless told otherwise, and the port an address
/// without one means.
pub(crate) const DEFAULT_PORT: u16 = 7323;

pub(crate) const PAIR_START: &str = "/v1/pair/start";
pub(crate) const PAIR_FINISH: &str = "/v1/pair/finish";
pub(crate) const HEALTH: &str = "/v1/health";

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
    fn hex_round_trips_and_refuses_odd_or_foreign_text() {
        assert_eq!(unhex(&hex(&[0, 15, 255])), Some(vec![0, 15, 255]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }
}
