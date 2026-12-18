//! MeetingRemote v1. Only a recording explicitly started in remote mode can be sent.
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, ensure, eyre};

use super::{MeetingManifest, MeetingSource, TrackManifest, TranscriptEntry};

const MAX_REPLY: u64 = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6 * 3600);

pub(super) fn transcribe(
    directory: &Path,
    manifest: &MeetingManifest,
    cancel: &AtomicBool,
) -> Result<Vec<TranscriptEntry>> {
    ensure!(
        manifest.remote_transcription && crate::labs::remote_meetings(),
        "Remote meeting transcription is off"
    );
    ensure!(!stopped(cancel), "Remote transcription interrupted");
    #[cfg(windows)]
    let ssh = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").ok_or_else(|| eyre!("Missing Windows system directory"))?,
    )
    .join("System32/OpenSSH/ssh.exe");
    #[cfg(not(windows))]
    let ssh = "ssh";
    let mut child = crate::desktop::background_process::command(ssh)
        .args([
            "-T",
            "-a",
            "-x",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oClearAllForwardings=yes",
            "-oConnectTimeout=15",
            "-oServerAliveInterval=30",
            "-oServerAliveCountMax=3",
            "hex-meetings",
            "~/meeting-worker/env/bin/python ~/meeting-worker/worker.py",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| eyre!("Could not start OpenSSH for remote transcription"))?;
    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let started = Instant::now();
    let reply = thread::scope(|scope| -> Result<Vec<u8>> {
        // Drain stdout concurrently. A stalled worker must never pin the recorder on write.
        let writer = scope.spawn(move || {
            let mut out = BufWriter::with_capacity(64 * 1024, stdin);
            send_track(&mut out, directory, "microphone.wav", &manifest.microphone)?;
            send_track(&mut out, directory, "system.wav", &manifest.system)?;
            out.flush()?;
            Ok::<_, color_eyre::Report>(())
        });
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(MAX_REPLY + 1).read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        });
        let status = loop {
            if stopped(cancel) || started.elapsed() >= TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(eyre!("Remote transcription interrupted or timed out"));
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error.into());
                }
            }
        };
        ensure!(
            status.success(),
            "Remote transcription failed. Check SSH and the meeting worker, then use Transcribe again."
        );
        writer.join().map_err(|_| eyre!("Audio upload failed"))??;
        Ok(reader
            .join()
            .map_err(|_| eyre!("Could not read remote transcript"))??)
    })?;
    decode(&reply, &manifest.microphone, &manifest.system)
}

fn stopped(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Acquire)
        || crate::desktop::process_exit::quitting()
        || !crate::labs::remote_meetings()
}

// Hex writes mono float WAV. Convert as we send so memory stays bounded and
// no extra copy of a recording is left behind. A missing source gets a 44-byte WAV.
fn send_track(
    out: &mut impl Write,
    directory: &Path,
    name: &str,
    track: &TrackManifest,
) -> Result<()> {
    let rate = track.sample_rate.unwrap_or(16_000);
    ensure!(
        rate == 16_000 && track.samples <= (u32::MAX as u64 - 44) / 2,
        "Unsupported remote track"
    );
    let size = track.samples as u32 * 2;
    out.write_all(&(44 + u64::from(size)).to_be_bytes())?;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + size).to_le_bytes())?;
    out.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
    out.write_all(&rate.to_le_bytes())?;
    out.write_all(&(rate * 2).to_le_bytes())?;
    out.write_all(b"\x02\0\x10\0data")?;
    out.write_all(&size.to_le_bytes())?;
    if size != 0 {
        let path = directory.join(name);
        ensure!(path.symlink_metadata()?.is_file(), "Invalid recording file");
        let mut wav = hound::WavReader::open(path)?;
        let spec = wav.spec();
        ensure!(
            spec.channels == 1
                && spec.sample_rate == rate
                && u64::from(wav.duration()) == track.samples,
            "Invalid remote track"
        );
        for sample in wav.samples::<f32>() {
            let pcm = (sample? * 32768.0).round() as i16;
            out.write_all(&pcm.to_le_bytes())?;
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
enum Role {
    You,
    Them,
}

fn decode(
    bytes: &[u8],
    mic: &TrackManifest,
    system: &TrackManifest,
) -> Result<Vec<TranscriptEntry>> {
    ensure!(
        bytes.len() as u64 <= MAX_REPLY,
        "Remote transcript too large"
    );
    let rows: Vec<(f64, Role, String)> =
        serde_json::from_slice(bytes).map_err(|_| eyre!("Invalid remote transcript"))?;
    let origin = mic
        .first_arrival_us
        .into_iter()
        .chain(system.first_arrival_us)
        .min()
        .unwrap_or_default()
        / 1000;
    let mut entries = Vec::with_capacity(rows.len());
    for (seconds, role, text) in rows {
        let (source, track) = match role {
            Role::You => (MeetingSource::Microphone, mic),
            Role::Them => (MeetingSource::System, system),
        };
        let duration = track.samples.div_ceil(16);
        let at = (seconds * 1000.0).round() as u64;
        let text = text.trim();
        ensure!(
            seconds >= 0.0
                && at < duration
                && !text.is_empty()
                && !text.contains(['\r', '\n', '\0']),
            "Invalid remote segment"
        );
        let offset = (track.first_arrival_us.unwrap_or_default() / 1000).saturating_sub(origin);
        // v1 supplies starts only. Bound the estimate by the next same-source line.
        entries.push(TranscriptEntry::new(
            source,
            offset + at,
            offset + duration.min(at + 5000),
            text,
        ));
    }
    entries.sort_by_key(|line| line.start_ms);
    let mut next = [u64::MAX; 2];
    for line in entries.iter_mut().rev() {
        let index = usize::from(line.source == MeetingSource::System);
        line.end_ms = line.end_ms.min(next[index]);
        next[index] = line.start_ms;
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format_is_big_endian_length_then_mono_pcm16_even_for_silence() {
        let dir = std::env::temp_dir().join(format!("hex-wire-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("microphone.wav");
        let mut wav = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for sample in [-1.0_f32, 0.0, 0.5, 1.0] {
            wav.write_sample(sample).unwrap();
        }
        wav.finalize().unwrap();
        let mic = TrackManifest {
            samples: 4,
            sample_rate: Some(16_000),
            ..Default::default()
        };
        let mut bytes = Vec::new();
        send_track(&mut bytes, &dir, "microphone.wav", &mic).unwrap();
        send_track(&mut bytes, &dir, "system.wav", &TrackManifest::default()).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert_eq!(&bytes[..8], &52_u64.to_be_bytes());
        assert_eq!(&bytes[60..68], &44_u64.to_be_bytes());
        let wav = hound::WavReader::new(&bytes[8..60]).unwrap();
        assert_eq!(wav.spec().channels, 1);
        assert_eq!(wav.spec().sample_rate, 16_000);
        assert_eq!(
            wav.into_samples::<i16>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            [-32768, 0, 16384, 32767]
        );
        assert_eq!(hound::WavReader::new(&bytes[68..]).unwrap().duration(), 0);
    }

    #[test]
    fn aligns_sources_before_sorting_and_preserves_overlap() {
        let mic = TrackManifest {
            samples: 160_000,
            first_arrival_us: Some(1_500_000),
            ..Default::default()
        };
        let system = TrackManifest {
            first_arrival_us: Some(500_000),
            ..mic.clone()
        };
        let rows = r#"[[0.25,"You","Привет"],[0.75,"Them","Hello"],[1.25,"You","ещё"]]"#;
        let entries = decode(rows.as_bytes(), &mic, &system).unwrap();
        assert_eq!(entries[0].source, MeetingSource::System);
        assert_eq!(entries[0].start_ms, 750);
        assert_eq!(entries[1].text, "Привет");
        assert_eq!((entries[1].start_ms, entries[1].end_ms), (1250, 2250));
        assert!(entries[0].end_ms > entries[1].start_ms);
    }

    #[test]
    fn rejects_incomplete_unknown_or_out_of_range_replies() {
        let track = TrackManifest {
            samples: 16_000,
            ..Default::default()
        };
        for bad in [
            "[",
            r#"[[0,"Host","x"]]"#,
            r#"[[-1,"You","x"]]"#,
            r#"[[1,"Them","x"]]"#,
            r#"[[0,"Them"," "]]"#,
        ] {
            assert!(decode(bad.as_bytes(), &track, &track).is_err());
        }
        assert!(decode(b"[]", &track, &track).unwrap().is_empty());
    }
}
