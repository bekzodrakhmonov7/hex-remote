//! Seam 1, Remote meetings: a device sends a finished meeting track's chunks
//! to a real `hex serve` on loopback HTTPS whose engine is a fake. The server
//! answers each with its text and timings, keeps none of it, and serves
//! dictation ahead of meeting work queued before it.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::TempDir;
use super::client::{Connection, MeetingChunk, Refused};
use super::dictation_tests::{files_in, one_second, pair, serve};
use super::model_tests::FakeCatalog;
use super::protocol::PROTOCOL_VERSION;
use super::serve::{CODE_LIFETIME, ServeConfig, Server};
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

pub(super) fn connection(paired: super::client::Paired) -> Connection {
    Connection::new(paired.server, paired.credentials, PROTOCOL_VERSION)
}

#[test]
fn a_meeting_chunk_comes_back_with_its_timings_and_the_server_keeps_nothing() {
    let dir = TempDir::new("meeting-chunk");
    let (server, heard) = serve(&dir);
    let device = connection(pair(&server));
    let before = files_in(dir.path());

    let MeetingChunk::Heard(transcript) = device.transcribe_meeting(&one_second(0.5)).unwrap()
    else {
        panic!("nothing came before the chunk");
    };

    assert_eq!(transcript.text, "16000 samples, loudest 0.50");
    let [segment] = transcript.segments.as_slice() else {
        panic!("one segment: {:?}", transcript.segments);
    };
    assert_eq!((segment.start_ms, segment.end_ms), (0, 1_000));
    assert_eq!(heard.lock().unwrap().len(), 1);
    assert_eq!(
        files_in(dir.path()),
        before,
        "a meeting chunk wrote to the server's folder"
    );
}

#[test]
fn an_offline_server_leaves_a_meeting_chunk_to_send_again() {
    let dir = TempDir::new("meeting-offline");
    let (server, heard) = serve(&dir);
    let device = connection(pair(&server));
    drop(server);

    let Err(Refused::Unreachable(reason)) = device.transcribe_meeting(&one_second(0.5)) else {
        panic!("an offline server answered a meeting chunk");
    };
    assert!(reason.contains("“Studio” is unreachable"), "{reason}");
    assert!(heard.lock().unwrap().is_empty());
}

/// A server whose fake engine holds the first clip it hears until the test
/// says so, and records every clip's length in the order it heard them.
pub(super) fn gated_server(dir: &TempDir) -> (Server, Arc<Mutex<Vec<usize>>>, Sender<()>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (release, gate) = channel::<()>();
    let gate = Mutex::new(Some(gate));
    let engine = TranscriptionEngine::fake(
        TranscriptionSelection {
            model: TranscriptionModelId::ParakeetV3,
            language: "en".into(),
        },
        Box::new({
            let heard = heard.clone();
            move |clip| {
                if let Some(gate) = gate.lock().unwrap().take() {
                    gate.recv().unwrap();
                }
                heard.lock().unwrap().push(clip.len());
                Ok(format!("{} samples", clip.len()))
            }
        }),
    );
    let server = Server::start(
        ServeConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            name: "Studio".into(),
            dir: dir.path().to_owned(),
            code_lifetime: CODE_LIFETIME,
            protocol: PROTOCOL_VERSION,
            catalog: Arc::new(FakeCatalog::default()),
        },
        engine,
    )
    .unwrap();
    (server, heard, release)
}

#[test]
fn dictation_is_served_ahead_of_meeting_work_queued_before_it() {
    const BUSY: usize = 100;
    const MEETING: usize = 300;
    const DICTATION: usize = 200;
    // Long enough for a loopback request to reach the server's engine.
    const ARRIVE: Duration = Duration::from_millis(800);
    let dir = TempDir::new("meeting-priority");
    let (server, heard, release) = gated_server(&dir);
    let device = connection(pair(&server));

    // One device's dictation keeps the engine busy.
    let busy = thread::spawn({
        let device = device.clone();
        move || device.transcribe(&vec![0.1; BUSY])
    });
    thread::sleep(ARRIVE);
    // A meeting chunk queues behind it, then another dictation arrives.
    let meeting = thread::spawn({
        let device = device.clone();
        move || device.transcribe_meeting(&vec![0.1; MEETING])
    });
    thread::sleep(ARRIVE);
    let dictation = thread::spawn({
        let device = device.clone();
        move || device.transcribe(&vec![0.1; DICTATION])
    });
    thread::sleep(ARRIVE);
    release.send(()).unwrap();

    assert_eq!(busy.join().unwrap().unwrap().text, "100 samples");
    assert_eq!(dictation.join().unwrap().unwrap().text, "200 samples");
    assert!(
        matches!(meeting.join().unwrap(), Ok(MeetingChunk::Preempted)),
        "the meeting chunk gave way to the dictation sent after it"
    );
    assert_eq!(*heard.lock().unwrap(), [BUSY, DICTATION]);

    // Sent again, the chunk is heard once no dictation is ahead of it.
    let MeetingChunk::Heard(transcript) = device.transcribe_meeting(&vec![0.1; MEETING]).unwrap()
    else {
        panic!("no dictation came first");
    };
    assert_eq!(transcript.text, "300 samples");
    assert_eq!(*heard.lock().unwrap(), [BUSY, DICTATION, MEETING]);
}
