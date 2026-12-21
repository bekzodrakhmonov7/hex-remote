# Glossary

## Transcription

**Transcription mode**
Where Hex turns speech into text for every feature (dictation, meetings, Annotate): either **Local** or **Remote**. Chosen at first launch; changeable later.
_Avoid_: backend, engine, provider

**Local** (transcription mode)
Speech models are downloaded to, chosen on, and run on the person's own device.
_Avoid_: offline mode

**Remote** (transcription mode)
Speech models are downloaded to, chosen on, and run on a **Remote server**. The device itself never downloads or runs a speech model.
_Avoid_: cloud mode

**Remote server**
A machine the person owns and runs themselves (for example a home GPU box) that does transcription for their Hex. Never a third-party or Hex-hosted service.
_Avoid_: cloud, provider, API

**Model**
A speech model that turns audio into text. In **Local** mode it lives on the device; in **Remote** mode it lives on the **Remote server**. Either way the person picks which one is used.

**Pairing**
The one-time step where a device and a **Remote server** come to trust each other, using a short code shown by the server. Pairing shares trust only — never history, settings, or meetings.
_Avoid_: sync, linking, login

**Paired device**
A device that has completed **Pairing** with a **Remote server** and may send it audio. One server can have many paired devices.

**Server-wide model**
The single **Model** a **Remote server** runs for all its **Paired devices**. Changing it from any paired device changes it for all of them.

## Relationships

- A person's Hex has exactly one **Transcription mode** at a time.
- In **Remote** mode, every **Model** download, change, and transcription happens on the **Remote server**.
- A failed **Remote** transcription never silently falls back to **Local**. Dictation refuses while the **Remote server** is unreachable; meetings keep recording on the device and are transcribed once it returns.
- A dictation the **Remote server** didn't answer for is held only in the device's memory until Retry sends it again; it is never written to disk.
- A **Remote server** keeps no audio or transcripts; recordings, history, and meetings live only on the device that captured them.
- In **Remote** mode only speech-to-text happens on the **Remote server**; transforms, paste, history, and hotkeys stay on the device.
- Either side of a **Pairing** can end it: the server revokes a **Paired device**, or the device forgets the server.
- Switching from **Local** to **Remote** keeps already-downloaded local **Models** until the person deletes them.
