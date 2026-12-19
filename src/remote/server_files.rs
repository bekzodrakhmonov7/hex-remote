//! What `hex serve` keeps between runs, all owner-only in its own folder:
//! its certificate and private key (made on the first run, so every Paired
//! device's pin stays valid), and its Paired devices, each with only a hash
//! of its device key. No audio or transcripts are ever stored here.

use std::fs;
use std::path::{Path, PathBuf};

use color_eyre::eyre::{Result, WrapErr, eyre};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use sha2::Digest;

use super::protocol::hex;

const CERTIFICATE: &str = "certificate.der";
const PRIVATE_KEY: &str = "private-key.der";
const DEVICES: &str = "devices.json";

/// `<support>/serve`.
pub(crate) fn default_dir() -> Result<PathBuf> {
    Ok(crate::app_paths::support_dir()?.join("serve"))
}

/// The server's TLS certificate and key.
pub(crate) struct Identity {
    pub(crate) certificate: CertificateDer<'static>,
    pub(crate) key: PrivateKeyDer<'static>,
    pub(crate) fingerprint: String,
}

impl Identity {
    /// The identity saved in `dir`, or a new self-signed one saved there.
    pub(crate) fn load_or_create(dir: &Path) -> Result<Self> {
        crate::app_paths::create_private_dir(dir)
            .wrap_err_with(|| format!("couldn't create {}", dir.display()))?;
        let certificate_path = dir.join(CERTIFICATE);
        let key_path = dir.join(PRIVATE_KEY);
        let (certificate, key) = if certificate_path.exists() || key_path.exists() {
            let certificate = fs::read(&certificate_path)
                .wrap_err_with(|| format!("couldn't read {}", certificate_path.display()))?;
            let key = fs::read(&key_path)
                .wrap_err_with(|| format!("couldn't read {}", key_path.display()))?;
            (certificate, key)
        } else {
            let made = rcgen::generate_simple_self_signed(vec![
                crate::net::pinned::SERVER_NAME.to_owned(),
            ])
            .map_err(|error| eyre!("couldn't make a certificate: {error}"))?;
            let certificate = made.cert.der().to_vec();
            let key = made.signing_key.serialize_der();
            crate::durable::write_private(&key_path, &key)?;
            crate::durable::write_private(&certificate_path, &certificate)?;
            (certificate, key)
        };
        Ok(Self {
            fingerprint: crate::net::pinned::fingerprint(&certificate),
            certificate: CertificateDer::from(certificate),
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)),
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Device {
    pub(crate) id: String,
    pub(crate) name: String,
    /// SHA-256 of the device key, hex.
    key_sha256: String,
    pub(crate) paired_at_ms: u64,
}

#[derive(Default, Deserialize, Serialize)]
struct DevicesFile {
    devices: Vec<Device>,
}

/// The Paired devices, saved in `devices.json` on every change.
pub(crate) struct Devices {
    path: PathBuf,
    devices: Vec<Device>,
}

impl Devices {
    /// A file that can't be read refuses to start the server rather than
    /// forget every pairing.
    pub(crate) fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(DEVICES);
        let devices = match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice::<DevicesFile>(&bytes)
                    .wrap_err_with(|| format!("{} isn't readable", path.display()))?
                    .devices
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                return Err(error).wrap_err_with(|| format!("couldn't read {}", path.display()));
            }
        };
        Ok(Self { path, devices })
    }

    /// Records a newly paired device; its id.
    pub(crate) fn add(&mut self, name: &str, key: &[u8]) -> Result<String> {
        let mut id = [0_u8; 8];
        getrandom::fill(&mut id).map_err(|error| eyre!("no secure random source: {error}"))?;
        let device = Device {
            id: hex(&id),
            name: name.to_owned(),
            key_sha256: key_hash(key),
            paired_at_ms: crate::desktop::events::now_ms(),
        };
        let mut devices = self.devices.clone();
        devices.push(device.clone());
        self.save(&devices)?;
        self.devices = devices;
        Ok(device.id)
    }

    /// The device `id` whose key is `key`.
    pub(crate) fn authenticate(&self, id: &str, key: &[u8]) -> Option<&Device> {
        // Comparing hashes: how long a comparison takes says nothing about
        // a key that would match.
        let hash = key_hash(key);
        self.devices
            .iter()
            .find(|device| device.id == id && device.key_sha256 == hash)
    }

    #[cfg(test)]
    pub(crate) fn list(&self) -> &[Device] {
        &self.devices
    }

    fn save(&self, devices: &[Device]) -> Result<()> {
        let json = serde_json::to_vec_pretty(&DevicesFile {
            devices: devices.to_vec(),
        })?;
        crate::durable::write_private(&self.path, &json)
            .wrap_err_with(|| format!("couldn't save {}", self.path.display()))
    }
}

fn key_hash(key: &[u8]) -> String {
    hex(&sha2::Sha256::digest(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_certificate_is_made_once_and_kept() {
        let dir = crate::remote::TempDir::new("serve");
        let first = Identity::load_or_create(dir.path()).unwrap();
        let again = Identity::load_or_create(dir.path()).unwrap();
        assert_eq!(first.fingerprint, again.fingerprint);
        assert_eq!(first.fingerprint.len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join(PRIVATE_KEY))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the private key is owner-only");
        }
    }

    #[test]
    fn devices_persist_with_only_a_hash_of_their_key() {
        let dir = crate::remote::TempDir::new("serve");
        let mut devices = Devices::load(dir.path()).unwrap();
        let id = devices.add("Laptop", b"secret-key").unwrap();
        let saved = fs::read_to_string(dir.path().join(DEVICES)).unwrap();
        assert!(!saved.contains("secret-key"));
        let devices = Devices::load(dir.path()).unwrap();
        assert_eq!(devices.list().len(), 1);
        assert!(devices.authenticate(&id, b"secret-key").is_some());
        assert!(devices.authenticate(&id, b"other-key").is_none());
        assert!(devices.authenticate("other", b"secret-key").is_none());
    }

    #[test]
    fn an_unreadable_devices_file_refuses_to_start() {
        let dir = crate::remote::TempDir::new("serve");
        fs::write(dir.path().join(DEVICES), "not json").unwrap();
        assert!(Devices::load(dir.path()).is_err());
    }
}
