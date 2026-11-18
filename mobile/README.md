# Neutrafi Remote (mobile companion)

Expo / React Native companion for the Neutrafi desktop, built as a **separate
MIT/Apache-2.0 client** of the documented
[Neutrafi Remote Protocol v1](../../docs/protocol/LOCAL_PROTOCOL.md). It links
no GPL DSP code and is App Store compatible. The desktop stays GPL-3.0.

The app is a local-network remote, not a streaming client: no desktop audio is
received or processed, and survey captures go phone → desktop only. There is no
account, cloud relay or telemetry.

## What is here

| Path | Purpose |
|---|---|
| `App.tsx` | Shell: theme, safe areas, three bottom tabs, pairing modal |
| `src/screens/PairScreen.tsx` | S-MOB-PAIR: QR scan + 6-digit code, paired state, forget |
| `src/screens/HomeScreen.tsx` | S-MOB-HOME: SVG volume knob, mute, Correction, hold-to-bypass, profiles |
| `src/screens/CalibrateScreen.tsx` | S-MOB-MEASURE / POSITION / RESULT: consent, top-down map, capture, result |
| `src/screens/SettingsScreen.tsx` | About, licence, protocol version, privacy |
| `src/components/` | Daylight Studio UI primitives, knob, map, chart, tab bar |
| `src/protocol/types.ts` | Typed messages mirroring `docs/protocol/schema.json` |
| `src/protocol/messages.ts` | Parse/encode + shape validation |
| `src/protocol/client.ts` | Typed WebSocket client + transport seam (pinning caveat) |
| `src/protocol/mockServer.ts` | In-process desktop: handshake, control, nine-point survey |
| `src/protocol/{sha256,pcm,knob,pairing}.ts` | Pure helpers with unit tests |
| `src/theme/` | Direction B Daylight Studio tokens (light + dark, system) |

Screens are the S-MOB-* frames from `the interface spec` §9 and the
`110-mobile` design page: 390 × 844 reference, 44 pt targets, bottom tabs
**Home / Calibrate / Settings**, no AR. The phone follows its own light/dark
setting.

## Run

Tested with Node **24.21.0**, npm 11.19, Expo SDK **58**.

```sh
cd mobile
npm install
npm run typecheck
npm test                    # jest-expo, no watchman needed
npx expo start              # Expo Go on a phone, or a development build
```

`npx expo start` needs a development build for the camera module; Expo Go
includes expo-camera on iOS/Android. On a simulator without a camera, use the
manual six-digit code.

The app works **without a desktop**: the `MockServer` completes the handshake,
mirrors a realistic state snapshot and runs a nine-point survey. On the Pair
screen, tap **Try the demo desktop** or enter any six digits. The mock pairing
token is stored with Expo SecureStore (Keychain / Keystore) so a relaunch keeps
the paired state; **Forget** removes it.

## Protocol and license boundary

`docs/protocol/` is the source of truth: prose is CC-BY-4.0; the schema,
examples and reference code are MIT OR Apache-2.0. The Rust crate
`rust/crates/nf-remote-proto` exposes the same messages under
`MIT OR Apache-2.0`; the desktop may use it without changing the companion's
licence. JSON fixtures in `docs/protocol/examples/` are validated by **both**
the Rust tests and this app's Jest suite (AJV + typed round-trip).

Design-token values are transcribed from `design/system/tokens.json`; see
[`NOTICE`](NOTICE). No GPL code or third-party correction data is copied.

## Tests

```sh
npm run typecheck
npm test
```

Jest covers:

* every fixture against `docs/protocol/schema.json` with AJV;
* typed parse → encode → parse round-trips;
* knob value math (arc mapping, clamping, 200 pt full-range drag, quantisation);
* SHA-256, base64 and f32le PCM chunk helpers;
* pairing URI parsing;
* mock control semantics (bypass never disables Correction) and the survey flow.

## Known gaps / next steps

* **Real network transport.** `src/protocol/client.ts` is typed and tested at
  the message level, but React Native's WebSocket cannot inspect the peer
  certificate, so certificate pinning must be provided by a native module
  before the app talks to a real desktop. The shipped app intentionally uses
  `MockServer` only. `WebSocketTransport` documents this and refuses to be
  constructed without a fingerprint.
* **mDNS/DNS-SD discovery** is specified but not implemented in JS; the QR and
  manual host fields are the current paths. A native Bonjour/NSD module is the
  next step.
* **Microphone capture** is simulated (a deterministic 1 kHz tone hashed and
  uploaded as f32le chunks). Real capture needs an audio module and the
  permission flow; the survey UI and protocol path are ready.
* Camera QR scanning requires a physical device / development build; the
  manual code path is always available.
* No App Store metadata, EAS config, screenshots or accessibility audit yet.
