# Neutrafi Remote (mobile companion)

Expo / React Native companion for the Neutrafi desktop, built as a **separate
MIT/Apache-2.0 client** of the documented
[Neutrafi Remote Protocol v1](../docs/protocol/LOCAL_PROTOCOL.md). It links
no GPL DSP code and is App Store compatible. The desktop stays AGPL-3.0-only.

The app connects directly to the desktop. It is a remote, not a streaming client: no desktop audio is
received or processed, and survey captures go phone → desktop only. There is no
account, cloud relay or telemetry.

## What is here

| Path                                        | Purpose                                                                                 |
| ------------------------------------------- | --------------------------------------------------------------------------------------- |
| `App.tsx`                                   | Shell: theme, safe areas, three bottom tabs, pairing modal                              |
| `src/screens/PairScreen.tsx`                | S-MOB-PAIR: QR scan + 6-digit code, paired state, forget                                |
| `src/screens/HomeScreen.tsx`                | S-MOB-HOME: SVG volume knob, mute, main switch, hold-to-bypass, profiles, output picker |
| `src/screens/CalibrateScreen.tsx`           | S-MOB-MEASURE / POSITION / RESULT: consent, top-down map, capture, result               |
| `src/screens/SettingsScreen.tsx`            | Appearance accent card, About, licence, protocol version, privacy                       |
| `src/components/`                           | Liquid Glass UI primitives, knob, map, chart, tab bar                                   |
| `src/protocol/types.ts`                     | Typed messages mirroring `docs/protocol/schema.json`                                    |
| `src/protocol/messages.ts`                  | Parse/encode + shape validation                                                         |
| `src/protocol/client.ts`                    | Typed WebSocket client + transport seam                                                 |
| `src/protocol/pinnedTransport.ts`           | WebSocket transport over the native pinned-TLS module                                   |
| `src/protocol/session.ts`                   | Switchable demo and real desktop session; real is the default with the native module    |
| `src/protocol/capture.ts`                   | 48 kHz mono f32 microphone capture and chunking                                         |
| `src/protocol/mockServer.ts`                | In-process desktop: handshake, control, output switching, simple survey                 |
| `src/protocol/{sha256,pcm,knob,pairing}.ts` | Pure helpers with unit tests                                                            |
| `modules/neutrafi-pinned-ws/`               | Local Expo module: Swift/Kotlin pinned TLS + PCM capture                                |
| `src/theme/`                                | Liquid Glass mobile tokens (light + dark, system)                                       |

Screens use a 390 × 844 reference, 44 pt targets and bottom tabs
**Home / Calibrate / Settings**, with no AR. The phone follows its own light/dark setting.

## Run

Tested with Node **24.21.0**, npm 11.19, Expo SDK **58**.

```sh
cd mobile
npm install
npm run typecheck
npm test                    # jest-expo, no watchman needed
npx expo start              # Expo Go on a phone, or a development build
```

`npx expo start` in Expo Go has no native module, so that build can only show the demo desktop and the Pair screen says so. A development or release build contains the native module and uses the real transport by default. Camera QR scanning needs a physical device or development build; on a simulator without a camera, use the manual six-digit code.

One build does both: tap **Try the demo desktop** to run the in-process `MockServer` in any build, and **Forget** or pairing a real desktop leaves the demo again. The demo completes the handshake, mirrors a realistic state snapshot with three outputs, switches volume, mute, Neutrafi, profiles and outputs, and runs a simple nine-point survey. It does not show the desktop-led step-by-step measurement: that needs a real desktop. Six digits are always a real pairing code when the module is present; only in the forced demo-only mode (`EXPO_PUBLIC_NEUTRAFI_TRANSPORT=mock`) is the demo the only choice. The mock pairing token is stored with Expo SecureStore (Keychain / Keystore) so a restart in demo mode opens the demo again; a restart after a real pairing connects to the real desktop. **Forget** removes the stored pairing. The accent colour chosen in Settings is stored separately and keeps its value across pairing changes.

## Development build with the real transport

The real transport is the default whenever the native module
`modules/neutrafi-pinned-ws/` is in the build. It lives there because the pinned
transport and microphone capture need Swift `URLSessionWebSocketTask` on iOS and
Kotlin `OkHttp` + `AudioRecord` on Android. Expo Go has no native module and can
only show the demo desktop. `EXPO_PUBLIC_NEUTRAFI_TRANSPORT=mock` forces that
demo-only mode for tests and scripts:

```sh
cd mobile
npx expo prebuild --clean                  # generates ios/ and android/ once
npx expo run:ios
npx expo run:android
```

The module is linked automatically from `modules/`
(`npx expo-modules-autolinking search` shows it). It does two things:

- **Pinned TLS.** The QR payload carries `fp=sha256:<64 hex>`; the native side
  hashes the DER leaf certificate and compares it in constant time before the
  WebSocket handshake can complete. A mismatch rejects with `pin_mismatch`; the
  app must be re-paired. Manual six-digit entry also needs the long code under
  **Settings > Remote devices > Details** on the desktop (copy it, or scan the
  QR). A pin from mDNS may be another device's, so pairing with the code also
  compares a check number on both screens (`src/protocol/codePairing.ts`). The
  module gives it random bytes from the platform.
- **48 kHz mono float32 capture.** `AudioRecord`/`AVAudioEngine` records the
  requested `capture_request.durationMs`, returns little-endian f32 base64, and
  `src/protocol/capture.ts` splits it into protocol chunks with a SHA-256 per
  chunk. Android requests `RECORD_AUDIO` through React Native; iOS uses the
  `NSMicrophoneUsageDescription` string and the system prompt.

The phone talks only to your desktop: pinned WSS messages for pairing, control,
the survey and the phone log you choose to send, and mDNS discovery on the
local network. There is no cloud, account, relay or telemetry. Captures go
phone → desktop and are deconvolved into room IRs on the desktop.

## Protocol and license boundary

`docs/protocol/` is the source of truth: prose is CC-BY-4.0; the schema,
examples and reference code are MIT OR Apache-2.0. The Rust crate
`rust/crates/nf-remote-proto` exposes the same messages under
`MIT OR Apache-2.0`; the desktop may use it without changing the companion's
licence. JSON fixtures in `docs/protocol/examples/` are validated by **both**
the Rust tests and this app's Jest suite (AJV + typed round-trip).

Design-token values are transcribed from the Neutrafi design tokens; see
[`NOTICE`](NOTICE). No GPL code or third-party correction data is copied.

## Tests

```sh
npm run typecheck
npm test
```

Jest covers:

- every fixture against `docs/protocol/schema.json` with AJV;
- typed parse → encode → parse round-trips;
- knob value math (arc mapping, clamping, 200 pt full-range drag, quantisation);
- SHA-256, base64 and f32le PCM chunk helpers;
- pairing URI parsing;
- the mock/network session seam, token selection and pin requirement;
- the check number, against the examples that the desktop's tests read too;
- native f32 base64 decoding, protocol chunk splitting and WSS URL building;
- mock control semantics (a bypass never turns Neutrafi off), output switching and the survey flow.

## Known gaps / next steps

- **Real-device verification.** CI builds an Android debug APK on mobile
  changes and an iOS simulator app when iOS-specific files change. The TLS-pin
  path, microphone permission and 48 kHz capture still need verification on
  real hardware; the JS seams (`PinnedWebSocketTransport`,
  `NativeCaptureBackend`, chunking) are unit-tested with fakes.
- Camera QR scanning requires a physical device / development build; the
  manual code path is always available.
- No App Store metadata, EAS config, screenshots or accessibility audit yet.
