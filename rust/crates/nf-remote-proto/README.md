# nf-remote-proto

Typed Serde message model for **Neutrafi Remote Protocol v1**
(`neutrafi.remote`). This crate is a pure document layer: no networking, TLS,
mDNS discovery, audio I/O or UI. It exists so the AGPL-3.0 desktop and the
MIT/Apache-2.0 mobile companion share one tested JSON contract without sharing
licence-encumbered code.

**Licence:** `MIT OR Apache-2.0` (see `LICENSE-MIT`, `LICENSE-APACHE`). The
crate is not AGPL; the desktop application remains AGPL-3.0.

Specification: [`docs/protocol/LOCAL_PROTOCOL.md`](../../../docs/protocol/LOCAL_PROTOCOL.md).
JSON Schema: [`docs/protocol/schema.json`](../../../docs/protocol/schema.json).
Shared fixtures: [`docs/protocol/examples/`](../../../docs/protocol/examples/).

## Build and test

```sh
cd rust
cargo fmt -p nf-remote-proto
cargo clippy -p nf-remote-proto --all-targets --no-deps -- -D warnings
cargo test -p nf-remote-proto
```

The tests read every fixture under `docs/protocol/examples/`, parse it through
the typed model, check the v1 value ranges and assert that serialising produces
the identical JSON value. The fixture set must cover all 34 message types.

## API tour

```rust
use nf_remote_proto::{Message, MessageBody, SetVolume, State};

let message = Message::new(
    "c-010",
    MessageBody::SetVolume(SetVolume { volume: 72.5 }),
);
let json = message.to_json()?;
let parsed = Message::parse_json(&json)?;
assert_eq!(parsed.body.type_name(), "set_volume");

// One authoritative snapshot. `bypassed` and `neutrafi_enabled` are
// independent; a momentary bypass never turns Neutrafi off.
let state: State = serde_json::from_str("...")?;
```

Key types:

| Type | Wire `type` | Notes |
|---|---|---|
| `Hello`, `HelloAck` | `hello`, `hello_ack` | client identity, auth methods, capabilities |
| `Auth`, `AuthOk` | `auth`, `auth_ok` | pairing token/code/session token; one-time pairing token |
| `PairingCommitment`, `PairingNonce`, `PairingReveal`, `PairingConfirm` | `pairing_commitment`, `pairing_nonce`, `pairing_reveal`, `pairing_confirm` | check number for a typed code; 32 random bytes per side |
| `Ack`, `ErrorPayload` | `ack`, `error` | `replyTo` correlation and stable `ErrorCode` |
| `State` | `state` | volume 0–100, mute, main switch, bypass, what plays, profiles, output, outputs (up to 32), headroom, survey |
| `SetVolume`, `SetMute`, `SetNeutrafi`, `BypassHold`, `BypassRelease`, `SwitchProfile`, `SwitchOutput` | control | exact command semantics in §9 |
| `SurveyJoin`, `PositionGuidance`, `CaptureRequest`, `CaptureUpload`, `CaptureResult`, `SurveyEnded` | survey | 48 kHz mono f32le chunks; sequence + SHA-256 |
| `PhoneLog` | `phone_log` | phone event log text, at most 131072 bytes (v1.6); the desktop redacts it again |

`Message::validate()` checks the protocol name, version, message id charset,
0–100 volume, −24…24 dB headroom, capture sample rate/channels/encoding, token
shape, 64-character lowercase SHA-256, and the other v1 ranges. `parse_json`
runs the same validation after deserialisation. Unknown object fields are
ignored for forward-compatible optional additions; unknown message types and
enum values are rejected.

## Notes

* `CaptureUpload.final_chunk` is serialised as `"final"` (Rust keyword
  avoidance).
* `CaptureUpload` carries base64 PCM in v1. The binary WebSocket framing in
  protocol §8.3 is reserved and not modeled here.
* No rate limiter is implemented; the desktop server owns §11.
