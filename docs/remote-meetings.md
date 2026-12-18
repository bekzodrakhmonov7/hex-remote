# Remote meeting transcription

Enable Meetings and turn on **Labs → Meetings → Remote meeting transcription**
only after configuring the server. The settings key is
`labs.remote_meetings`. The default is off. This setting covers every new
meeting recording, including automatically started recordings. It does not
upload earlier recordings, imports, or dictation.

## Connect an existing MeetingRemote worker

On the computer running Hex, install the OpenSSH client. On Windows Hex uses
the system OpenSSH client. In your personal SSH config, add `hex-meetings`
as a second name on the existing worker's Host line. For example, change
`Host my-worker` to `Host my-worker hex-meetings`. The entry must set
HostName to the actual server. Keep the existing User and IdentityFile.

Verify the server's fingerprint through a trusted channel before adding it
to known_hosts. Check the connection without uploading audio.

    ssh -T -oBatchMode=yes -oStrictHostKeyChecking=yes hex-meetings "test -x ~/meeting-worker/env/bin/python && test -r ~/meeting-worker/worker.py"

Use a trusted server and an account restricted to the worker. SSH protects
the connection. The server sees the full microphone and system sound,
including notifications, and processes each track in a temporary file.
Confirm permission to record and transfer the call before starting.

## Record and retry

Stop the meeting to send the recording. The Transcribing indicator stays
active until the worker responds. No live transcript, local meeting speech
model, voice clustering or live chapters run in this mode. The server detects
language. Hex saves the transcript in the existing meeting and exports
Markdown. The usual audio and meeting retention settings still apply.

If SSH fails, correct the connection, leave the remote lab on and select
**Meetings → failed recording → ⋯ → Transcribe again…** before audio expires.
A retry sends both tracks again and publishes into the same meeting. There
is no unattended retry or fallback to local recognition. Switching the lab
off cancels an outstanding transfer but cannot recall audio already sent.

## New Ubuntu server

For an existing worker, skip this section. On a new server, use a dedicated
account with Python 3.10–3.12 and venv. Copy the included
[`worker.py`](../tools/meeting-remote/worker.py) into a private
`~/meeting-worker` directory and run these commands there once.

```sh
umask 077
python3 -m venv env
env/bin/python -m pip install "faster-whisper>=1.1,<2" "av==16.1.0"
env/bin/python -c 'from faster_whisper import WhisperModel; WhisperModel("small", device="cpu", compute_type="int8")'
```

The last command downloads the model. The worker uses cached weights only.

## Worker protocol

Hex invokes `~/meeting-worker/env/bin/python ~/meeting-worker/worker.py`.
Standard input contains two consecutive frames, microphone then system.
Each is an eight-byte unsigned big-endian byte length followed by a mono
16 kHz PCM16 WAV, with an empty WAV for a missing track. The worker must
exit successfully and write only a JSON array of triples to standard output,
for example `[[0.25,"You","Hello"],[1.1,"Them","Hi"]]`. Times are seconds
from each track's start. Hex aligns them on the capture clock. Since v1
omits end times, each line ends at the earliest of the next line from that
source, five seconds later, or the end of the track. Overlapping sources
remain separate. Responses are limited to 8 MiB and the job to six hours.
