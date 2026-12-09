<p align="center"><img src="docs/assets/readme-header.png" alt="Neutrafi: system-wide EQ with room and headphone correction" width="100%"></p>

# Neutrafi

[![Rust](https://github.com/neutrafi/neutrafi/actions/workflows/rust.yml/badge.svg)](https://github.com/neutrafi/neutrafi/actions/workflows/rust.yml) [![Mobile](https://github.com/neutrafi/neutrafi/actions/workflows/mobile.yml/badge.svg)](https://github.com/neutrafi/neutrafi/actions/workflows/mobile.yml) [![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

Neutrafi is an open-source, system-wide equalizer with room and headphone correction. A desktop app (Rust core, Tauri shell, React UI) applies a correction profile to everything you play. Your phone can act as the measurement microphone for room correction. The same correction is also available inside a DAW as a CLAP, VST3 and AU plugin.

It is an alpha. Public-release qualification, multi-device hardware testing, and signed and notarized builds are still required. See [implementation status](the project status).

## What is included

- **System-wide EQ** with a 10-band graphic EQ, up to 16 parametric bands and a preamp, plus an Equalizer APO-compatible import and export subset (`rust/crates/nf-eq`, `nf-apo`).
- **Headphone correction** from AutoEQ-style or CSV files you supply. Neutrafi bundles no headphone profiles (`nf-headphone`).
- **Room correction** with sine-sweep measurement, impulse-response analysis and an IIR correction designer. The phone captures microphone audio and streams it to the desktop (`nf-room`, `nf-correction`, `mobile/`).
- **Profiles and a Preference target** that bundle output, correction, tone and safety settings (`nf-profile`, `nf-target`).
- **Monitor Correction plugin** (CLAP, with VST3 and AUv2 wrappers) that loads the desktop profile in a DAW (`nf-plugin`, `rust/plugin-wrapper`).
- **Phone companion** (Expo / React Native) that talks to the desktop over the local network with a pinned-TLS pairing flow, under the [Neutrafi Remote Protocol](docs/protocol/LOCAL_PROTOCOL.md) (`mobile/`).

The live system-audio path currently uses a macOS Core Audio tap (`nf-audio-macos`). The desktop app has no account, telemetry or cloud dependency, and audio is processed in memory.

The earlier native Swift macOS app was removed on 2026-11-29. Features that only it had, such as global hotkeys, media keys, USB monitor volume and Shortcuts actions, are tracked as a port backlog in [the port backlog](the port backlog).

## Build

See [BUILDING.md](BUILDING.md). In short:

```sh
cd rust
cargo test --workspace
cd ui && npm ci && npm run tauri:dev
```

## Documentation

[Architecture](ARCHITECTURE.md) · [Realtime rules](REALTIME_AUDIO.md) · [Building](BUILDING.md) · [Hardware qualification](DEVICE_COMPATIBILITY.md) · [Contributing](CONTRIBUTING.md) · [Releasing](RELEASING.md) · [Security and privacy](SECURITY.md) · [Rust workspace](rust/README.md) · [Mobile companion](mobile/README.md)

[Code of conduct](CODE_OF_CONDUCT.md) · [Support](SUPPORT.md) · [AI policy](AI_POLICY.md) · [Changelog](CHANGELOG.md)

Design sources (the FigCraft design file, design tokens, icon set and brand assets) live in the private `neutrafi/neutrafi-design` repository. Maintainers clone it into `design/`, which this repository ignores; paths such as `design/icons/svg/app-mark.svg` in code comments refer to that checkout.

## License

Copyright © 2026 Neutrafi contributors. Licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (AGPL-3.0-only). The protocol crate `nf-remote-proto` and the mobile companion are MIT OR Apache-2.0.
