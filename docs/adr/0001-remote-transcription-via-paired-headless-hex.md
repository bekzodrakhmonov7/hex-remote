---
status: proposed
---

# Remote transcription via a paired headless Hex

Hex gains a **Remote** transcription mode, chosen at first launch before any model downloads, in which dictation, meetings, and Annotate send audio to a **Remote server** the person owns and the device never downloads or runs a speech model. The server is Hex itself running headless (`hex serve`), reached over HTTPS after a one-time **Pairing** (local-network discovery or typed address, plus a short code shown by the server, with the server's certificate pinned) — because reusing Hex's own model catalog, downloads, speech detector, and single-engine scheduling makes "download and change the model on the server" behave exactly like Local mode, and a persistent HTTPS connection keeps dictation latency low.

## Considered Options

- **SSH per job (today's `labs.remote_meetings`)** — rejected: a new `ssh` process per dictation adds noticeable latency, config lives only in the user's SSH config, and streaming live transcripts is awkward. The lab is retired in favour of Remote mode.
- **Separate worker script on the server** — rejected: duplicates model management and diverges from Local behaviour.
- **Third-party or Hex-hosted transcription APIs** — rejected: the server must be the person's own machine to keep Hex's local-first, no-retained-audio promise.

## Consequences

- The Local/Remote choice ships in first-run and Settings › General rather than Labs, a deliberate exception to the Labs-first rule that needs maintainer sign-off.
- `hex serve` listens beyond `127.0.0.1`, a new security boundary: only paired devices may connect, either side can end a pairing, and both sides check a protocol version on every connection.
- The server keeps no audio or transcripts; one server-wide model serves all paired devices, with dictation prioritised over meeting and Annotate work.
- Remote failures never silently fall back to Local; dictation refuses while the server is unreachable, while meetings keep recording on the device and transcribe once the server returns.
- Live meeting and Annotate audio streams as one HTTPS request per chunk the device already cuts, not over a WebSocket: each request carries its own priority, retry, and answer, and neither side needs a WebSocket stack or a connection kept alive through sleep and network changes.
