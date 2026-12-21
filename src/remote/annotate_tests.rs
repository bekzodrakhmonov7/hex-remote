//! Seam 1, Remote Annotate: a device sends an Annotate capture's pieces to
//! a real `hex serve` on loopback HTTPS whose engine is a fake. The server
//! answers each with its words and the model that heard them, keeps none
//! of it, and serves dictation ahead of Annotate work queued before it.

use std::thread;
use std::time::Duration;

use super::TempDir;
use super::client::{Background, HeardWords, Refused};
use super::dictation_tests::{files_in, one_second, pair, serve};
use super::meeting_tests::{connection, gated_server};
use crate::transcription::models::TranscriptionModelId;

#[test]
fn an_annotate_piece_comes_back_with_its_words_and_model_and_the_server_keeps_nothing() {
    let dir = TempDir::new("annotate-piece");
    let (server, heard) = serve(&dir);
    let device = connection(pair(&server));
    let before = files_in(dir.path());

    let Background::Heard(HeardWords { transcript, model }) =
        device.transcribe_words(&one_second(0.5)).unwrap()
    else {
        panic!("nothing came before the piece");
    };

    assert_eq!(transcript.text, "16000 samples, loudest 0.50");
    let [segment] = transcript.segments.as_slice() else {
        panic!("one segment: {:?}", transcript.segments);
    };
    assert_eq!((segment.start_ms, segment.end_ms), (0, 1_000));
    assert_eq!(model, Some(TranscriptionModelId::ParakeetV3));
    assert_eq!(heard.lock().unwrap().len(), 1);
    assert_eq!(
        files_in(dir.path()),
        before,
        "an Annotate piece wrote to the server's folder"
    );
}

#[test]
fn an_offline_server_fails_an_annotate_piece_as_unreachable() {
    let dir = TempDir::new("annotate-offline");
    let (server, heard) = serve(&dir);
    let device = connection(pair(&server));
    drop(server);

    let Err(Refused::Unreachable(reason)) = device.transcribe_words(&one_second(0.5)) else {
        panic!("an offline server answered an Annotate piece");
    };
    assert!(reason.contains("“Studio” is unreachable"), "{reason}");
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn dictation_is_served_ahead_of_annotate_work_queued_before_it() {
    const BUSY: usize = 100;
    const PIECE: usize = 300;
    const DICTATION: usize = 200;
    // Long enough for a loopback request to reach the server's engine.
    const ARRIVE: Duration = Duration::from_millis(800);
    let dir = TempDir::new("annotate-priority");
    let (server, heard, release) = gated_server(&dir);
    let device = connection(pair(&server));

    let busy = thread::spawn({
        let device = device.clone();
        move || device.transcribe(&vec![0.1; BUSY])
    });
    thread::sleep(ARRIVE);
    let piece = thread::spawn({
        let device = device.clone();
        move || device.transcribe_words(&vec![0.1; PIECE])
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
        matches!(piece.join().unwrap(), Ok(Background::Preempted)),
        "the Annotate piece gave way to the dictation sent after it"
    );
    assert_eq!(*heard.lock().unwrap(), [BUSY, DICTATION]);
}
