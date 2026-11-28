# Architecture

Neutrafi is a Rust workspace (`rust/`) with a Tauri desktop shell, a React UI, a DAW plugin and a separate phone companion (`mobile/`). Product signal path: Apps → Correction → Tone → Safety → Output.

```text
React UI (rust/ui)  ⇄  Tauri commands (rust/apps/desktop)
                              │
   nf-profile · nf-target · nf-headphone · nf-apo      (documents, import/export)
   nf-room · nf-correction                             (measurement analysis, correction stage)
   nf-eq                                               (filter engine, shared with the plugin)
   nf-devices                                          (device and per-app audio service)
   nf-audio-macos                                      (Core Audio tap and measurement)
   nf-remote-server ⇄ nf-remote-proto ⇄ mobile/        (phone companion, local network)
   nf-plugin → plugin-wrapper (VST3, AUv2)             (DAW monitor correction)
```

## Crates

Each crate has a one-line purpose in `rust/README.md`. The ones that shape the design:

- `nf-eq` owns the filter model (RBJ biquads, Equalizer APO vocabulary). The desktop and the plugin use the same coefficients.
- `nf-correction` owns the dedicated Correction stage, so room and headphone correction never leak into the user's tone EQ. Parameter changes cross to the audio thread as an immutable fixed-size bank through a lock-free triple buffer.
- `nf-profile` is the versioned Profile document: output binding, correction, tone, safety and provenance. Newer schema versions are rejected, not reinterpreted. Correction is capped at +6 dB boost and −12 dB cut.
- `nf-devices` is the platform-neutral device service. macOS has a real backend. Windows and Linux return an explicit Unsupported error, so the UI states the limitation instead of pretending a control worked.
- `nf-audio-macos` creates a private system tap, a private aggregate and one IOProc that calls a Rust stereo processor. It also runs the exclusive room measurement, which suspends the live tap while it runs and restores it afterwards. See `rust/crates/nf-audio-macos/README.md`.

## Desktop shell

Tauri commands return `{ code, message, line? }` errors. Profiles persist under the app data directory (`profiles/<id>.json` plus `active.json`). The UI also runs in a browser against an in-memory mock, which is how the Playwright E2E tests run.

## Phone companion

`nf-remote-server` advertises over mDNS, serves WebSocket over TLS with a self-signed identity whose fingerprint travels in the pairing QR, and stores only hashes of pairing tokens. It is off by default. `nf-remote-proto` is the MIT OR Apache-2.0 message model shared with `mobile/`. The phone is a controller and a microphone: no desktop audio is streamed to it. Specification: `docs/protocol/LOCAL_PROTOCOL.md`.

## Plugin

`nf-plugin` is a CLAP built on a vendored, patched nih-plug. VST3 and AUv2 come from wrapping the CLAP with clap-wrapper. Heavy work, such as the filter bank and the response graph, runs on a worker thread, never in `process()`. The plugin and desktop exchange profiles as described in `docs/protocol/PLUGIN_IPC.md`.

## Live macOS audio path

One private tap, one private aggregate and one IOProc, so Core Audio keeps capture and render on one clock. Stopping the tap restores unprocessed system playback, which can be louder than the attenuated signal. System Audio Recording permission is required. The Windows and Linux graph engine is a planned backend, not implemented. Planning documents live in `project notes`.

Features that existed only in the removed Swift app (media keys, hotkeys, USB monitor volume, per-app volume, recording and spectrum, route groups, Shortcuts) are listed as a port backlog in `the port backlog`.
