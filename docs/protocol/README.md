# Neutrafi Remote Protocol

**v1 (wire version 1), stable 2026-11-18.**

* [`LOCAL_PROTOCOL.md`](LOCAL_PROTOCOL.md) — normative specification: mDNS
  discovery, QR/6-digit pairing, pinned TLS, JSON messages, control and survey
  capture, errors, limits, privacy and security.
* [`schema.json`](schema.json) — JSON Schema 2020-12 for every message.
* [`examples/`](examples/) — one complete fixture per message type, shared by
  the Rust crate tests and the mobile Jest suite.
* `../../rust/crates/nf-remote-proto/` — Serde model under
  `MIT OR Apache-2.0`.
* `../../mobile/` — separate MIT/Apache-2.0 Expo client: mock desktop by default,
  pinned-TLS/microphone development build for a real desktop.
* [`PLUGIN_IPC.md`](PLUGIN_IPC.md) — separate local-only, Unix-socket control
  protocol between the desktop app and the DAW plugin (status + "Disable
  systemwide"); not part of NFRP and not reachable over the network.

**Licensing.** Prose is CC-BY-4.0. The schema, examples and reference code are
`MIT OR Apache-2.0`. The protocol is documented so the permissively licensed
mobile companion can be a separate work from the AGPL-3.0 desktop application.
