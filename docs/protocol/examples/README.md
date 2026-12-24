# Protocol examples

Every file is a complete v1 message: `protocol`, `version`, `id`, `type`,
`payload`. They are the shared interoperability fixtures for the protocol:

* `rust/crates/nf-remote-proto/tests/fixtures.rs` parses, validates and
  serialises each file back to the identical JSON value;
* `mobile/src/protocol/__tests__/fixtures.test.ts` validates each file against
  [`../schema.json`](../schema.json) with AJV and round-trips it through the
  typed client.

`limits.jsonl` holds one case per line at and just past each field limit. A case
puts `value`, a repeated text (`repeat`) or a repeated list entry (`items`) at
`path` in the named example, and `ok` says whether a reader accepts the message.
Rust and the phone both run every case, and AJV runs those without
`beyondSchema`. Text limits count characters, not bytes.

`pairing_number.jsonl` holds one worked example of the pairing check number per
line: `pin`, `phoneNonce` and `desktopNonce` go in, `commitment` and `number`
come out. Rust and the phone both compute every line, so the two programs cannot
show different numbers for the same connection.

Files (one per message type):

| File | Direction | Purpose |
|---|---|---|
| `hello.json` | phone → desktop | client identity and capabilities |
| `hello_ack.json` | desktop → phone | auth methods and server capabilities |
| `auth.json` | phone → desktop | pairing code (QR/token variants use `token`) |
| `pairing_commitment.json` | desktop → phone | answer to a right code: SHA-256 that fixes the desktop nonce (v1.9) |
| `pairing_nonce.json` | phone → desktop | the phone's 32 random bytes (v1.9) |
| `pairing_reveal.json` | desktop → phone | the desktop nonce the commitment fixed (v1.9) |
| `pairing_confirm.json` | phone → desktop | the person at the phone saw the same number (v1.9) |
| `auth_ok.json` | desktop → phone | session token + one-time pairing token |
| `state.json` | desktop → phone | authoritative volume/mute/main switch/state snapshot |
| `set_volume.json` | phone → desktop | volume 0–100 |
| `set_mute.json` | phone → desktop | mute |
| `set_neutrafi.json` | phone → desktop | main switch |
| `bypass_hold.json` | phone → desktop | momentary A/B (never turns Neutrafi off) |
| `bypass_release.json` | phone → desktop | restore pre-hold state |
| `forget_device.json` | phone → desktop | forget this paired phone on the desktop (v1.4) |
| `switch_profile.json` | phone → desktop | active profile |
| `switch_output.json` | phone → desktop | default output from `state.outputs` (v1.5) |
| `ack.json` | desktop → phone | positive command result |
| `error.json` | desktop → phone | `pairing_invalid` example |
| `survey_join.json` | phone → desktop | join as phone mic |
| `survey_leave.json` | phone → desktop | leave the joined survey (v1.4) |
| `position_guidance.json` | desktop → phone | map, next point, uncertainty, level |
| `capture_request.json` | desktop → phone | sweep + tail + sync margin, 48 kHz mono f32le |
| `capture_ready.json` | phone → desktop | recording started; desktop may play the sweep |
| `capture_upload.json` | phone → desktop | tiny final PCM chunk + SHA-256 |
| `capture_result.json` | desktop → phone | metrics, uncertainty improvement, preview |
| `survey_ended.json` | desktop → phone | completed/cancelled/desktop-ended |
| `remote_view.json` | desktop → phone | current calibration step and the actions the phone may send (v1.3) |
| `remote_action.json` | phone → desktop | an action from the phone remote (v1.3) |
| `phone_log.json` | phone → desktop | redacted phone event log for the desktop log folder (v1.6) |
| `mic_stream_request.json` | desktop → phone | start a continuous mic stream in binary `OVS1` frames (v1.3) |
| `mic_stream_stop.json` | either way | stop a mic stream (v1.3) |
| `position_update.json` | desktop → phone | live mic position for the map (v1.3) |
| `motion_state.json` | phone → desktop | phone held still or moving (v1.3) |

`capture_upload.json` contains eight float32 samples
(`0, 0.125, -0.25, 0.5, -0.5, 0, 0.25, -0.125`) encoded as little-endian f32
and standard base64; the SHA-256 covers the decoded bytes. Do not regenerate
the hash from the base64 text.

See [`../LOCAL_PROTOCOL.md`](../LOCAL_PROTOCOL.md) for semantics, and
[`../schema.json`](../schema.json) for strict field definitions.
