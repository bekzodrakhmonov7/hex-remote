//! Meetings in Remote mode (`GLOSSARY.md`): a meeting recorded on this
//! device is transcribed by its paired `hex serve` (a real one on
//! loopback HTTPS with a fake engine), keeps its transcript here, and waits
//! for the server when it doesn't answer instead of failing.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::remote::TempDir;
use crate::remote::dictation_tests::{files_in, remote_device, serve_at};
use crate::transcription::models::TranscriptionSelection;

const ID: &str = "1790000000300-4001";
const SECONDS: usize = 3;

/// A stopped recording with three seconds of microphone audio, as the
/// recorder leaves it before the final pass.
fn recorded_meeting() -> (PathBuf, MeetingManifest) {
    let directory = root().unwrap().join(ID);
    fs::create_dir_all(&directory).unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/meetings/1790000000000-1001");
    let mut manifest: MeetingManifest =
        serde_json::from_slice(&fs::read(fixture.join("manifest.json")).unwrap()).unwrap();
    manifest.id = ID.into();
    manifest.status = MeetingStatus::Transcribing;
    manifest.notes = None;
    manifest.microphone.samples = (SECONDS * 16_000) as u64;
    let mut wav = hound::WavWriter::create(
        directory.join(&manifest.microphone.file),
        hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for _ in 0..SECONDS * 16_000 {
        wav.write_sample(0.5_f32).unwrap();
    }
    wav.finalize().unwrap();
    write_manifest(&directory, &manifest).unwrap();
    // The recorder's lock, free once it stopped.
    drop(ActiveMeeting::acquire(&directory).unwrap());
    (directory, manifest)
}

/// No model or speech detector file appeared on this device.
fn assert_no_local_model() {
    let models = crate::app_paths::models_dir().unwrap();
    assert!(
        !models.exists() || files_in(&models).is_empty(),
        "a model or speech detector file appeared on the device"
    );
}

#[test]
fn a_remote_meeting_is_transcribed_by_the_server_and_kept_only_on_the_device() {
    let support = TempDir::new("meeting-device");
    let server_dir = TempDir::new("meeting-server");
    let (_server, heard, _remote) = remote_device(&support, &server_dir);
    let server_files = files_in(server_dir.path());
    let (directory, manifest) = recorded_meeting();

    let entries = transcript::transcribe_timed(
        &directory,
        &manifest,
        &TranscriptionSelection::default(),
        None,
    )
    .unwrap()
    .entries;

    let texts: Vec<&str> = entries.iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!(texts, ["48000 samples, loudest 0.50"]);
    assert_eq!(entries[0].source, MeetingSource::Microphone);
    assert_eq!(heard.lock().unwrap().len(), 1, "one chunk, one request");
    assert_eq!(
        files_in(server_dir.path()),
        server_files,
        "the server kept the meeting's audio or text"
    );
    assert_no_local_model();
}

#[test]
fn a_meeting_the_server_cant_hear_waits_for_it_and_transcribes_once_it_is_back() {
    let support = TempDir::new("meeting-waits");
    let server_dir = TempDir::new("meeting-waits-server");
    let (server, heard, _remote) = remote_device(&support, &server_dir);
    let address = server.address();
    drop(server);
    let (directory, manifest) = recorded_meeting();

    let waiting =
        finish::finish_transcription(&directory, manifest, &TranscriptionSelection::default())
            .expect("an offline server is no failure");

    assert_eq!(waiting.status, MeetingStatus::Interrupted);
    assert_eq!(waiting.error, None);
    assert!(directory.join(FINAL_PENDING_FILE).exists());
    assert!(
        directory.join(&waiting.microphone.file).exists(),
        "the recording stays"
    );
    assert!(!final_transcript_exists(&directory));
    assert_eq!(
        recovery::stranded(),
        [ID],
        "the pending-finals pass picks it up"
    );
    assert!(recovery::awaiting_server());
    assert_no_local_model();

    // The server is back where the device paired with it.
    let (_server, heard_again) = serve_at(&server_dir, address);
    let entries = transcript::transcribe_timed(
        &directory,
        &waiting,
        &TranscriptionSelection::default(),
        None,
    )
    .unwrap()
    .entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].text, "48000 samples, loudest 0.50");
    assert!(heard.lock().unwrap().is_empty());
    assert_eq!(heard_again.lock().unwrap().len(), 1);
    assert_no_local_model();
}

#[test]
fn transcribe_again_runs_on_the_server() {
    let support = TempDir::new("meeting-again");
    let server_dir = TempDir::new("meeting-again-server");
    let (_server, heard, _remote) = remote_device(&support, &server_dir);
    let (directory, manifest) = recorded_meeting();

    let again = transcript::transcribe_again(
        &directory,
        &manifest,
        &TranscriptionSelection::default(),
        None,
        Default::default(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();

    let texts: Vec<&str> = again
        .entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(texts, ["48000 samples, loudest 0.50"]);
    assert_eq!(heard.lock().unwrap().len(), 1);
    assert_no_local_model();
}

#[test]
fn a_meeting_never_falls_back_to_a_local_model_without_a_server() {
    let support = TempDir::new("meeting-unpaired");
    // SAFETY: nextest runs each test in its own process, and nothing else
    // in this one reads the environment concurrently.
    unsafe { std::env::set_var("HEX_APPLICATION_SUPPORT_DIR", support.path()) };
    let _remote = crate::transcription::mode::remote_for_test();
    let (directory, manifest) = recorded_meeting();

    let Err(error) = transcript::transcribe_timed(
        &directory,
        &manifest,
        &TranscriptionSelection::default(),
        None,
    ) else {
        panic!("a meeting was transcribed without a server");
    };

    assert!(
        format!("{error:#}").contains("No Remote server is paired"),
        "{error:#}"
    );
    assert!(!crate::remote::awaits_server(&error));
    assert_no_local_model();
}

/// The in-call transcript's length, in seconds of microphone audio.
const LIVE_SECONDS: usize = 20;

/// One second of loud microphone audio at `second` of the track.
fn live_packet(second: usize) -> AudioPacket {
    AudioPacket {
        source: MeetingSource::Microphone,
        pts_us: None,
        arrival_us: 0,
        position: (second * 16_000) as u64,
        sample_rate: 16_000,
        samples: vec![0.5; 16_000],
        resumed: false,
    }
}

/// How far the in-call transcript covers the microphone, once it does.
fn live_coverage(directory: &Path) -> Option<u64> {
    let path = directory.join(transcript::ROLLING_FILE);
    if !path.exists() {
        return None;
    }
    read_ndjson::<transcript::RollingLine>(&path)
        .unwrap()
        .into_iter()
        .collect::<transcript::RollingView>()
        .covered_ms
        .microphone
}

#[test]
fn the_in_call_transcript_waits_out_an_offline_server_and_catches_up_without_losing_audio() {
    use std::thread;
    use std::time::{Duration, Instant};

    let support = TempDir::new("live-device");
    let server_dir = TempDir::new("live-server");
    let (server, heard, _remote) = remote_device(&support, &server_dir);
    // The in-call transcript runs on its own thread.
    let _everywhere = crate::transcription::mode::remote_on_every_thread_for_test();
    let address = server.address();
    drop(server);
    let directory = support.path().join("live");
    fs::create_dir_all(&directory).unwrap();
    let mut rolling = transcript::Rolling::start(
        directory.clone(),
        TranscriptionSelection::default(),
        speakers::LiveNames::default(),
    );
    let mut feed = rolling.feed().unwrap();

    // Capture hands over its audio without waiting on the server.
    let offered = Instant::now();
    for second in 0..LIVE_SECONDS {
        feed.offer(&live_packet(second));
    }
    assert!(offered.elapsed() < Duration::from_millis(500));
    // Long enough for the worker to find the server offline.
    thread::sleep(Duration::from_secs(1));
    assert_eq!(live_coverage(&directory), None);
    assert_eq!(
        fs::read_to_string(directory.join(transcript::ERROR_FILE)).ok(),
        None,
        "an offline server stopped the in-call transcript"
    );

    // The server is back where the device paired with it.
    let (_server, heard_again) = serve_at(&server_dir, address);
    let caught_up = Instant::now();
    while live_coverage(&directory).is_none() {
        assert!(
            caught_up.elapsed() < Duration::from_secs(20),
            "the in-call transcript never caught up"
        );
        thread::sleep(Duration::from_millis(100));
    }
    feed.flush();
    drop(feed);
    drop(rolling.finish());

    assert!(heard.lock().unwrap().is_empty());
    let heard_samples: usize = heard_again.lock().unwrap().iter().map(Vec::len).sum();
    assert!(
        heard_samples >= LIVE_SECONDS * 16_000,
        "audio offered while the server was offline went missing: {heard_samples} samples"
    );
    assert!(!directory.join(transcript::ERROR_FILE).exists());
    assert_no_local_model();
}
