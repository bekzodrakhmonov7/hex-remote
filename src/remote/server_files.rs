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
const DEVICES_LOCK: &str = "devices.lock";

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

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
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

/// The Paired devices in `devices.json`, read afresh on every check and
/// change so `hex serve revoke`, run beside a running server, takes effect
/// on that device's next request. Changes hold `devices.lock`, so a revoke
/// and a Pairing at the same moment never undo each other.
pub(crate) struct Devices {
    path: PathBuf,
}

/// What `hex serve revoke` did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Revocation {
    Revoked(Device),
    NoSuchDevice,
    /// Several Paired devices share the name; revoke one by its id.
    Ambiguous(Vec<Device>),
}

impl Devices {
    /// A file that can't be read refuses to start the server rather than
    /// forget every pairing.
    pub(crate) fn load(dir: &Path) -> Result<Self> {
        let devices = Self {
            path: dir.join(DEVICES),
        };
        devices.read()?;
        Ok(devices)
    }

    /// Records a newly paired device; its id.
    pub(crate) fn add(&self, name: &str, key: &[u8]) -> Result<String> {
        let mut id = [0_u8; 8];
        getrandom::fill(&mut id).map_err(|error| eyre!("no secure random source: {error}"))?;
        let device = Device {
            id: hex(&id),
            name: name.to_owned(),
            key_sha256: key_hash(key),
            paired_at_ms: crate::desktop::events::now_ms(),
        };
        let _lock = self.lock()?;
        let mut devices = self.read()?;
        devices.push(device.clone());
        self.save(&devices)?;
        Ok(device.id)
    }

    /// The device `id` whose key is `key`. A file that can no longer be
    /// read lets no device in.
    pub(crate) fn authenticate(&self, id: &str, key: &[u8]) -> Option<Device> {
        // Comparing hashes: how long a comparison takes says nothing about
        // a key that would match.
        let hash = key_hash(key);
        let devices = self
            .read()
            .inspect_err(|error| {
                tracing::error!(error = %format!("{error:#}"), "hex serve couldn't read its Paired devices");
            })
            .ok()?;
        devices
            .into_iter()
            .find(|device| device.id == id && device.key_sha256 == hash)
    }

    pub(crate) fn list(&self) -> Result<Vec<Device>> {
        self.read()
    }

    /// Ends the Pairing of the device named `name` (or with id `name`),
    /// whose next request is then refused as unpaired.
    pub(crate) fn revoke(&self, name: &str) -> Result<Revocation> {
        let _lock = self.lock()?;
        let mut devices = self.read()?;
        let matches: Vec<usize> = match devices.iter().position(|device| device.id == name) {
            Some(by_id) => vec![by_id],
            None => devices
                .iter()
                .enumerate()
                .filter(|(_, device)| device.name == name)
                .map(|(index, _)| index)
                .collect(),
        };
        match matches[..] {
            [] => Ok(Revocation::NoSuchDevice),
            [index] => {
                let revoked = devices.remove(index);
                self.save(&devices)?;
                Ok(Revocation::Revoked(revoked))
            }
            _ => Ok(Revocation::Ambiguous(
                matches
                    .iter()
                    .map(|&index| devices[index].clone())
                    .collect(),
            )),
        }
    }

    fn read(&self) -> Result<Vec<Device>> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(serde_json::from_slice::<DevicesFile>(&bytes)
                .wrap_err_with(|| format!("{} isn't readable", self.path.display()))?
                .devices),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => {
                Err(error).wrap_err_with(|| format!("couldn't read {}", self.path.display()))
            }
        }
    }

    /// Held while a change reads, edits, and saves the file.
    fn lock(&self) -> Result<fs::File> {
        let path = self.path.with_file_name(DEVICES_LOCK);
        if let Some(parent) = path.parent() {
            crate::app_paths::create_private_dir(parent)
                .wrap_err_with(|| format!("couldn't create {}", parent.display()))?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .wrap_err_with(|| format!("couldn't open {}", path.display()))?;
        fs2::FileExt::lock_exclusive(&file)
            .wrap_err_with(|| format!("couldn't lock {}", path.display()))?;
        Ok(file)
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
        let devices = Devices::load(dir.path()).unwrap();
        let id = devices.add("Laptop", b"secret-key").unwrap();
        let saved = fs::read_to_string(dir.path().join(DEVICES)).unwrap();
        assert!(!saved.contains("secret-key"));
        let devices = Devices::load(dir.path()).unwrap();
        assert_eq!(devices.list().unwrap().len(), 1);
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

    #[test]
    fn revoking_by_name_or_id_removes_only_that_device() {
        let dir = crate::remote::TempDir::new("serve");
        let devices = Devices::load(dir.path()).unwrap();
        let laptop = devices.add("Laptop", b"laptop-key").unwrap();
        let phone = devices.add("Phone", b"phone-key").unwrap();
        let Revocation::Revoked(revoked) = devices.revoke("Laptop").unwrap() else {
            panic!("Laptop wasn't revoked");
        };
        assert_eq!(revoked.id, laptop);
        assert!(devices.authenticate(&laptop, b"laptop-key").is_none());
        assert!(devices.authenticate(&phone, b"phone-key").is_some());
        assert!(matches!(
            devices.revoke(&phone).unwrap(),
            Revocation::Revoked(device) if device.name == "Phone"
        ));
        assert!(devices.list().unwrap().is_empty());
        assert_eq!(devices.revoke("Laptop").unwrap(), Revocation::NoSuchDevice);
    }

    #[test]
    fn a_name_two_devices_share_revokes_neither() {
        let dir = crate::remote::TempDir::new("serve");
        let devices = Devices::load(dir.path()).unwrap();
        devices.add("Laptop", b"one").unwrap();
        devices.add("Laptop", b"two").unwrap();
        assert!(matches!(
            devices.revoke("Laptop").unwrap(),
            Revocation::Ambiguous(both) if both.len() == 2
        ));
        assert_eq!(devices.list().unwrap().len(), 2);
    }
}
