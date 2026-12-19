//! HTTPS to a Remote server (`src/remote`), whose certificate is trusted by
//! its fingerprint alone: the one this device pinned at Pairing, or, during
//! Pairing itself, whatever the server presents, which Pairing then proves
//! through the code. No web PKI, no proxy, TLS 1.3 only (Rustls with ring,
//! the same on every OS), one request per connection.

use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, StreamOwned,
};
use sha2::Digest;

/// The name both sides use for TLS; the fingerprint, not the name, is what
/// is checked.
pub const SERVER_NAME: &str = "hex-serve";
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

/// Which certificate the server must present.
#[derive(Clone, Copy, Debug)]
pub enum Pin<'a> {
    /// The certificate with this SHA-256 fingerprint ([`fingerprint`]).
    Fingerprint(&'a str),
    /// Any certificate, reported in [`Response::fingerprint`]: only for
    /// Pairing, which then proves that certificate through the code.
    Unpinned,
}

pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a [(&'a str, String)],
    pub body: &'a [u8],
    pub timeout: Duration,
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The fingerprint of the certificate the server presented.
    pub fingerprint: String,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// No connection, or it broke before a whole response arrived.
    Unreachable(String),
    /// The server presented a certificate other than the pinned one.
    CertificateChanged,
    /// The server answered something that isn't an HTTP response.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(reason) => write!(formatter, "couldn't reach the server: {reason}"),
            Self::CertificateChanged => formatter
                .write_str("the server's certificate isn't the one this device paired with"),
            Self::Invalid(reason) => write!(formatter, "the server answered badly: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

/// The SHA-256 fingerprint of a DER certificate, as lowercase hex.
pub fn fingerprint(certificate: &[u8]) -> String {
    sha2::Sha256::digest(certificate)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The crypto every Remote connection uses, server side included. Rustls
/// marks ring's provider deprecated only because it lacks post-quantum key
/// exchange; aws-lc-rs, which has it, needs CMake and NASM on Windows.
#[allow(deprecated)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Sends `request` to `address` (`host:port`) and reads the whole response.
pub fn send(address: &str, pin: Pin<'_>, request: &Request<'_>) -> Result<Response, Error> {
    let verifier = Arc::new(Verifier {
        expected: match pin {
            Pin::Fingerprint(fingerprint) => Some(fingerprint.to_ascii_lowercase()),
            Pin::Unpinned => None,
        },
        presented: Mutex::default(),
        provider: provider(),
    });
    let config = ClientConfig::builder_with_provider(verifier.provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| Error::Invalid(error.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(SERVER_NAME).expect("a valid DNS name");
    let connection = ClientConnection::new(Arc::new(config), name)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    let tcp = connect(address, request.timeout)?;
    let mut tls = StreamOwned::new(connection, tcp);
    let failed = |error: std::io::Error| {
        if verifier.rejected() {
            Error::CertificateChanged
        } else {
            Error::Unreachable(error.to_string())
        }
    };
    tls.write_all(&head(request)).map_err(failed)?;
    tls.write_all(request.body).map_err(failed)?;
    tls.flush().map_err(failed)?;
    let mut raw = Vec::new();
    match (&mut tls).take(MAX_RESPONSE_BYTES).read_to_end(&mut raw) {
        Ok(_) => {}
        // A peer that closes without close_notify after a whole response.
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof && !raw.is_empty() => {}
        Err(error) => return Err(failed(error)),
    }
    let presented = verifier.presented().unwrap_or_default();
    parse(&raw, presented)
}

fn connect(address: &str, timeout: Duration) -> Result<TcpStream, Error> {
    let addresses: Vec<SocketAddr> = address
        .to_socket_addrs()
        .map_err(|error| Error::Unreachable(format!("{address}: {error}")))?
        .collect();
    let mut last = format!("{address} has no address");
    for candidate in addresses {
        match TcpStream::connect_timeout(&candidate, timeout) {
            Ok(stream) => {
                let timeouts = stream
                    .set_read_timeout(Some(timeout))
                    .and_then(|()| stream.set_write_timeout(Some(timeout)));
                timeouts.map_err(|error| Error::Unreachable(error.to_string()))?;
                return Ok(stream);
            }
            Err(error) => last = format!("{address}: {error}"),
        }
    }
    Err(Error::Unreachable(last))
}

fn head(request: &Request<'_>) -> Vec<u8> {
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {SERVER_NAME}\r\nConnection: close\r\nContent-Length: {}\r\n",
        request.method,
        request.path,
        request.body.len()
    );
    for (name, value) in request.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head.into_bytes()
}

fn parse(raw: &[u8], fingerprint: String) -> Result<Response, Error> {
    let end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| Error::Invalid("no response headers".into()))?;
    let head = std::str::from_utf8(&raw[..end])
        .map_err(|_| Error::Invalid("response headers aren't text".into()))?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| Error::Invalid("no status line".into()))?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Ok(Response {
        status,
        headers,
        body: raw[end + 4..].to_vec(),
        fingerprint,
    })
}

#[derive(Debug)]
struct Verifier {
    expected: Option<String>,
    presented: Mutex<Option<String>>,
    provider: Arc<CryptoProvider>,
}

impl Verifier {
    fn presented(&self) -> Option<String> {
        self.presented
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Whether the handshake failed on the pin.
    fn rejected(&self) -> bool {
        matches!(
            (&self.expected, self.presented()),
            (Some(expected), Some(presented)) if *expected != presented
        )
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let presented = fingerprint(end_entity.as_ref());
        // A fingerprint is public, so a plain comparison leaks nothing.
        let matches = self
            .expected
            .as_ref()
            .is_none_or(|expected| *expected == presented);
        *self
            .presented
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(presented);
        if matches {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
