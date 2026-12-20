//! `hex serve` with its `devices` and `revoke`, `hex remote pair` and
//! `forget`, and the paired server's line in `hex status`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use color_eyre::eyre::{Result, WrapErr, eyre};

use super::client::{self, Credentials, ServerState};
use super::protocol::PROTOCOL_VERSION;
use super::serve::{CODE_LIFETIME, ServeConfig, Server};
use super::server_files::{Device, Devices, Revocation};
use crate::app_settings::{AppSettings, TranscriptionMode};
use crate::control::RemoteServerReport;

static STOP: AtomicBool = AtomicBool::new(false);

/// `hex serve`: the transcription engine, model, and speech detector in
/// Local mode, listening for Paired devices until Ctrl-C. Never a window,
/// keyboard hook, or microphone.
pub(crate) fn serve(listen: SocketAddr, name: Option<String>) -> Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .try_init();
    // Settings errors never prevent a start; the server only reads the model.
    let settings = AppSettings::load().unwrap_or_default();
    // The server is where models live, whatever this computer's own Hex uses.
    crate::transcription::mode::set(TranscriptionMode::Local);
    crate::transcription::speech_detector::start_download();
    let selection = settings.transcription.clone();
    let engine = crate::transcription::engine::TranscriptionEngine::start_parked(selection.clone())
        .wrap_err("couldn't start the transcription engine")?;
    let name = name
        .or_else(super::host_name)
        .unwrap_or_else(|| "Hex server".into());
    let server = Server::start(
        ServeConfig {
            bind: listen,
            name: name.clone(),
            dir: super::server_files::default_dir()?,
            code_lifetime: CODE_LIFETIME,
            protocol: PROTOCOL_VERSION,
            catalog: std::sync::Arc::new(super::server_models::Disk),
        },
        engine,
    )?;
    ctrlc::set_handler(|| STOP.store(true, Ordering::Release))
        .wrap_err("couldn't watch for Ctrl-C")?;
    let definition = crate::transcription::models::definition(selection.model);
    let installed = crate::transcription::models::is_installed(&definition, &selection.language);
    println!("Hex server “{name}” listening on {}", server.address());
    // Discovery only saves typing an address, so its failure never stops
    // the server.
    let _advertisement = match super::discovery::advertise(
        &name,
        server.address(),
        PROTOCOL_VERSION,
    ) {
        Some(Ok(advertisement)) => {
            println!("Advertised on the local network as “{name}”");
            Some(advertisement)
        }
        Some(Err(error)) => {
            println!(
                "Not advertised on the local network ({error:#}); devices can still type this computer's address"
            );
            None
        }
        None => None,
    };
    println!("Certificate fingerprint: {}", server.fingerprint());
    println!(
        "Model: {}{}",
        definition.name,
        if installed {
            ""
        } else {
            " (not installed yet)"
        }
    );
    if let Some(code) = server.pairing_code() {
        println!(
            "Pairing code: {} (works once, for {} minutes)",
            code.display(),
            CODE_LIFETIME.as_secs() / 60
        );
        println!(
            "On your device, run: hex remote pair <this computer's address> {}",
            code.display().replace(' ', "")
        );
    }
    server.wait(&STOP);
    Ok(())
}

/// `hex remote pair`: pairs, then saves the device key (owner-only) and the
/// server's address, name, and fingerprint (settings.json).
pub(crate) fn pair(address: &str, code: &str, name: Option<String>) -> Result<()> {
    let server = super::pair_device(address, code, name, &Credentials::default_path()?)
        .map_err(|error| eyre!("Couldn't pair: {error:#}"))?;
    let before = AppSettings::load()?;
    let mut after = before.clone();
    after.remote_server = Some(server.clone());
    before
        .update(&after)
        .wrap_err("couldn't save the paired server")?;
    println!("Paired with “{}” at {}.", server.name, server.address);
    if before.transcription_mode == TranscriptionMode::Local {
        println!(
            "Transcription stays on this device until you run: hex settings set transcription_mode remote"
        );
    }
    Ok(())
}

/// `hex serve devices`: the Paired devices, one per line.
pub(crate) fn devices() -> Result<()> {
    let devices = Devices::load(&super::server_files::default_dir()?)?.list()?;
    if devices.is_empty() {
        println!("No Paired devices. Run `hex serve` and pair one with the code it prints.");
    }
    for device in devices {
        println!("{}", device_line(&device));
    }
    Ok(())
}

fn device_line(device: &Device) -> String {
    let at = crate::meeting::query::iso_local(device.paired_at_ms);
    let paired = at.get(..16).unwrap_or(&at).replacen('T', " ", 1);
    format!("{}  (id {}, paired {paired})", device.name, device.id)
}

/// `hex serve revoke`: ends one device's Pairing, also for a server
/// running now (it reads its Paired devices on every request).
pub(crate) fn revoke(name: &str) -> Result<()> {
    match Devices::load(&super::server_files::default_dir()?)?.revoke(name)? {
        Revocation::Revoked(device) => {
            println!(
                "Revoked “{}”. Its next request will be refused as no longer paired.",
                device.name
            );
            Ok(())
        }
        Revocation::NoSuchDevice => Err(eyre!(
            "No Paired device is called “{name}”. List them with `hex serve devices`."
        )),
        Revocation::Ambiguous(devices) => Err(eyre!(
            "{} Paired devices are called “{name}”; revoke one by its id:\n{}",
            devices.len(),
            devices
                .iter()
                .map(device_line)
                .collect::<Vec<_>>()
                .join("\n")
        )),
    }
}

/// `hex remote forget`: removes this device's key and the paired server
/// from settings.json, so status reads "No server paired".
pub(crate) fn forget() -> Result<()> {
    let before = AppSettings::load()?;
    super::forget_this_device(&before, |after| {
        before
            .update(after)
            .map(drop)
            .wrap_err("couldn't forget the paired server")
    })?;
    match before.remote_server {
        Some(server) => println!(
            "Forgot “{}”. Its server still lists this device until `hex serve revoke` there.",
            server.name
        ),
        None => println!("No Remote server was paired."),
    }
    Ok(())
}

/// How the paired server answers, for `hex status`; `None` when no server
/// is paired, without touching the network.
pub(crate) fn server_status() -> Option<RemoteServerReport> {
    let server = AppSettings::load().ok()?.remote_server?;
    let state = Credentials::default_path()
        .ok()
        .and_then(|path| Credentials::load_for(&path, &server.fingerprint))
        .map_or(ServerState::Rejected, |credentials| {
            client::check(&server, &credentials, PROTOCOL_VERSION)
        });
    Some(RemoteServerReport {
        name: server.name,
        address: server.address,
        state: state.label().into(),
        message: state.message(),
    })
}
