# nf-remote-server

AGPL-3.0-only desktop server for **Neutrafi Remote Protocol v1**.
The wire types are shared with the MIT/Apache-2.0 mobile companion through
[`nf-remote-proto`](../nf-remote-proto); this crate is never linked into the
phone app.

## What it does

* advertises `_neutrafi._tcp.local.` over mDNS with the v1 TXT records;
* generates and persists a self-signed ECDSA P-256 TLS identity, exposing the
  SHA-256 of the DER leaf as `sha256:<hex>`;
* accepts WebSocket-over-TLS (`wss`) control connections at `/v1`;
* runs a 120 s pairing window with a six-digit code **and** a one-time QR
  token — either credential burns on first use, five wrong attempts invalidate
  the session;
* gives a phone that used the code no token before both sides confirmed the same
  check number: `pairing_question` has the number to show, `answer_pairing`
  takes the answer;
* stores only SHA-256 hashes of long-lived pairing tokens in
  `<app data>/remote/paired-devices.json` and supports revoke;
* routes control and survey traffic through the [`RemoteBackend`] trait.

The server is **off by default**. Constructing it or starting mDNS is an
explicit desktop action.

## API sketch

```rust,ignore
let mut config = RemoteServerConfig::new(data_dir);
config.desktop_name = "Studio Mac".to_owned();
let server = RemoteServer::start(config, Arc::new(my_backend)).await?;
let ticket = server.start_pairing()?;
let qr_uri = server.pairing_uri(&ticket);
```

`RemoteBackend` is synchronous and expected to be quick: the desktop applies
commands to its own in-memory audio state and profile store.

## Security notes and current gaps

* TLS 1.2 floor, 1.3 preferred. The client pin is compared in constant time.
* Origin headers are rejected; only text frames and the `/v1` path are
  accepted; text frames are capped at 256 KiB.
* Non-private peers are rejected while `lan_only` is set (default).
* The private key is persisted with `0600` on Unix. Moving it to the OS
  keychain is future work (protocol §12.2).
* The pinned client verifier is pin-first; the certificate includes IP SANs so
  hostname validation can be layered on later.
* State events are emitted immediately after mutations. The protocol allows
  coalescing to 10/s; this implementation relies on the control-command rate
  limit for v1.
* The desktop shell exposes an active-survey object through
  `neutrafi-desktop`'s `survey_session` module; without one, `survey_join`
  correctly answers `survey_not_active`. The server routes the whole
  join → capture upload → result flow and emits `survey_ended` when a
  `CaptureOutcome` says the survey completed. Both paths are covered by the
  crate and desktop integration tests.
