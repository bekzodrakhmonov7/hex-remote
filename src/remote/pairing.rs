//! Pairing's cryptography (`GLOSSARY.md`): a short code turned into a strong
//! shared secret both sides can prove, bound to the server's certificate.
//!
//! The code alone is too short to send or hash: a man in the middle could
//! try every code offline against what it saw. SPAKE2 (a password-
//! authenticated key exchange) instead lets each wrong guess cost one live
//! attempt, which the server counts ([`MAX_FAILURES`]). Both proofs and the
//! device key are keyed by the exchanged secret and the fingerprint of the
//! certificate the device saw, so a device that reached any other server
//! proves nothing the real server accepts, and pins nothing.

use ring::hmac;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

/// Digits in a pairing code.
const CODE_DIGITS: usize = 6;
/// Wrong proofs a code survives before the server retires it.
pub(crate) const MAX_FAILURES: u32 = 5;
const DEVICE: &[u8] = b"hex-device";
const SERVER: &[u8] = b"hex-server";

/// A pairing code: [`CODE_DIGITS`] digits, shown as `123 456`.
#[derive(Clone, Eq, PartialEq)]
pub(crate) struct Code(String);

impl std::fmt::Debug for Code {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Code(…)")
    }
}

impl Code {
    pub(crate) fn generate() -> Self {
        // Uniform: draw again above the largest multiple of a million.
        const SPAN: u32 = 1_000_000;
        const LIMIT: u32 = u32::MAX - u32::MAX % SPAN;
        loop {
            let mut bytes = [0_u8; 4];
            getrandom::fill(&mut bytes).expect("the OS random source");
            let value = u32::from_le_bytes(bytes);
            if value < LIMIT {
                return Self(format!("{:06}", value % SPAN));
            }
        }
    }

    /// A code as typed: spaces and dashes ignored.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let digits: String = text
            .chars()
            .filter(|character| !matches!(character, ' ' | '-'))
            .collect();
        (digits.len() == CODE_DIGITS && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(Self(digits))
    }

    pub(crate) fn display(&self) -> String {
        let (head, tail) = self.0.split_at(CODE_DIGITS / 2);
        format!("{head} {tail}")
    }

    fn password(&self) -> Password {
        Password::new(self.0.as_bytes())
    }
}

/// The device's half of the exchange, kept until the server answers.
pub(crate) struct DeviceExchange(Spake2<Ed25519Group>);

/// Starts the exchange on the device: the message to send the server.
pub(crate) fn device_start(code: &Code) -> (DeviceExchange, Vec<u8>) {
    let (state, message) = Spake2::<Ed25519Group>::start_a(
        &code.password(),
        &Identity::new(DEVICE),
        &Identity::new(SERVER),
    );
    (DeviceExchange(state), message)
}

impl DeviceExchange {
    /// The secret, from the server's message. A wrong code still yields a
    /// secret; only the proofs show it differs.
    pub(crate) fn finish(self, server_message: &[u8]) -> Option<Secret> {
        self.0.finish(server_message).ok().map(Secret::new)
    }
}

/// The server's half: its message and the secret, from the device's message.
pub(crate) fn server_answer(code: &Code, device_message: &[u8]) -> Option<(Secret, Vec<u8>)> {
    let (state, message) = Spake2::<Ed25519Group>::start_b(
        &code.password(),
        &Identity::new(DEVICE),
        &Identity::new(SERVER),
    );
    let secret = state.finish(device_message).ok()?;
    Some((Secret::new(secret), message))
}

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Device,
    Server,
}

impl Role {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Device => b"hex-pair-proof\0device\0",
            Self::Server => b"hex-pair-proof\0server\0",
        }
    }
}

/// The secret one exchange agreed on.
pub(crate) struct Secret(hmac::Key);

impl Secret {
    fn new(secret: Vec<u8>) -> Self {
        let secret = Zeroizing::new(secret);
        Self(hmac::Key::new(hmac::HMAC_SHA256, &secret))
    }

    /// `role`'s proof that it holds this secret and the certificate with
    /// `fingerprint`.
    pub(crate) fn proof(&self, role: Role, fingerprint: &str) -> Vec<u8> {
        self.sign(role.label(), fingerprint)
    }

    pub(crate) fn verify(&self, role: Role, fingerprint: &str, proof: &[u8]) -> bool {
        hmac::verify(&self.0, &message(role.label(), fingerprint), proof).is_ok()
    }

    /// The key the device presents on every later request. Never sent:
    /// both sides derive it.
    pub(crate) fn device_key(&self, fingerprint: &str) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.sign(b"hex-device-key\0", fingerprint))
    }

    fn sign(&self, label: &[u8], fingerprint: &str) -> Vec<u8> {
        hmac::sign(&self.0, &message(label, fingerprint))
            .as_ref()
            .to_vec()
    }
}

fn message(label: &[u8], fingerprint: &str) -> Vec<u8> {
    [label, fingerprint.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINGERPRINT: &str = "aa";

    fn exchange(device_code: &Code, server_code: &Code) -> (Secret, Secret) {
        let (device, message) = device_start(device_code);
        let (server, answer) = server_answer(server_code, &message).unwrap();
        (device.finish(&answer).unwrap(), server)
    }

    #[test]
    fn the_same_code_proves_both_sides_and_derives_one_device_key() {
        let code = Code::generate();
        let (device, server) = exchange(&code, &code);
        let proof = device.proof(Role::Device, FINGERPRINT);
        assert!(server.verify(Role::Device, FINGERPRINT, &proof));
        assert!(device.verify(
            Role::Server,
            FINGERPRINT,
            &server.proof(Role::Server, FINGERPRINT)
        ));
        assert_eq!(
            *device.device_key(FINGERPRINT),
            *server.device_key(FINGERPRINT)
        );
    }

    #[test]
    fn a_wrong_code_or_another_certificate_proves_nothing() {
        let (device, server) = exchange(
            &Code::parse("111111").unwrap(),
            &Code::parse("111112").unwrap(),
        );
        assert!(!server.verify(
            Role::Device,
            FINGERPRINT,
            &device.proof(Role::Device, FINGERPRINT)
        ));
        let code = Code::generate();
        let (device, server) = exchange(&code, &code);
        assert!(!server.verify(Role::Device, FINGERPRINT, &device.proof(Role::Device, "bb")));
        // A proof never stands in for the other side's.
        assert!(!server.verify(
            Role::Device,
            FINGERPRINT,
            &server.proof(Role::Server, FINGERPRINT)
        ));
    }

    #[test]
    fn codes_are_six_digits_typed_with_or_without_separators() {
        let code = Code::generate();
        assert_eq!(code.display().len(), 7);
        assert_eq!(Code::parse(&code.display()), Some(code));
        assert_eq!(Code::parse("123-456"), Code::parse("123456"));
        assert!(Code::parse("12345").is_none());
        assert!(Code::parse("12345a").is_none());
        assert_eq!(format!("{:?}", Code::parse("123456").unwrap()), "Code(…)");
    }
}
