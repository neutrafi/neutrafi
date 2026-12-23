<p align="center"><img src="docs/assets/readme-header.png" alt="Neutrafi: system-wide EQ with room and headphone correction" width="100%"></p>

<p align="center">
  <a href="https://github.com/neutrafi/neutrafi/actions/workflows/rust.yml"><img src="https://img.shields.io/github/actions/workflow/status/neutrafi/neutrafi/rust.yml?branch=main&label=rust&style=flat&color=1c1e26&labelColor=0d0f14" alt="Rust CI"></a>
  <a href="https://github.com/neutrafi/neutrafi/actions/workflows/mobile.yml"><img src="https://img.shields.io/github/actions/workflow/status/neutrafi/neutrafi/mobile.yml?branch=main&label=mobile&style=flat&color=1c1e26&labelColor=0d0f14" alt="Mobile CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-1c1e26?labelColor=0d0f14" alt="License: AGPL-3.0-only"></a>
  <a href="https://github.com/sponsors/Kallz02"><img src="https://img.shields.io/badge/sponsor-Kallz02-1c1e26?logo=githubsponsors&logoColor=f5f7fb&labelColor=0d0f14" alt="Sponsor on GitHub"></a>
</p>

<p align="center">
  <a href="https://neutrafi.com/docs/guide/">Docs</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="DEVICE_COMPATIBILITY.md">Status</a> ·
  <a href="https://github.com/neutrafi/neutrafi/discussions">Discussions</a> ·
  <a href="https://github.com/sponsors/Kallz02">Sponsor</a>
</p>

Neutrafi is an open-source, system-wide EQ with room and headphone correction for macOS, Windows and Linux. A desktop app (Rust core, Tauri shell, React UI) applies a Correction Profile to everything you play. Your phone can act as the measurement microphone for room correction, and the same Correction runs inside a DAW as a CLAP plugin with VST3 and AUv2 wrappers on macOS.

> **Alpha:** Public-release qualification, multi-device hardware testing, and signed and notarized builds are still required. Hardware compatibility, latency and audio quality are not verified.

| Area | Details | Crates / Dir |
| --- | --- | --- |
| **System-wide EQ** | 10-band graphic EQ, up to 16 parametric bands, preamp, and Equalizer APO import/export subset | `nf-eq`, `nf-apo` |
| **Room correction** | Sine-sweep measurement, impulse-response analysis, IIR Correction designer, and Verify workflow | `nf-room`, `nf-correction` |
| **Headphone correction** | Import AutoEQ-style or CSV headphone correction files you supply (no files bundled) | `nf-headphone` |
| **Monitor Correction plugin** | Loads the desktop Profile inside a DAW as CLAP, with VST3 and AUv2 wrappers on macOS | `nf-plugin`, `rust/plugin-wrapper` |
| **Phone as mic** | Expo / React Native companion pairing over the local network with pinned TLS (`neutrafi.remote` v1) | `mobile/`, `nf-remote-proto` |

The live system-audio path uses a Core Audio tap (`nf-audio-macos`) on macOS 14.2+, an audio effect on each output (`nf-audio-windows`, `nf-windows-effect`) on Windows 11, and PipeWire (`nf-audio-linux`) on Linux. Neutrafi has no account, telemetry or cloud dependency. Playback audio is processed in memory and never uploaded; room measurement recordings stay on this computer, and you can clear them at any time.

## Quick start

See [BUILDING.md](BUILDING.md) for full prerequisites (current stable Rust, Node 22+, npm, Xcode or Command Line Tools on macOS 14.2+, the Tauri prerequisites on Windows, and PipeWire on Linux for live audio).

```sh
cd rust
cargo test --workspace
cd ui && npm ci && npm run tauri:dev
```

On Windows, [build the installer](BUILDING.md#windows-installer): it sets up the effect that changes the sound.

## Documentation

[Website & Docs](https://neutrafi.com/docs/guide/) · [Architecture](ARCHITECTURE.md) · [Realtime rules](REALTIME_AUDIO.md) · [Building](BUILDING.md) · [Hardware qualification](DEVICE_COMPATIBILITY.md) · [Contributing](CONTRIBUTING.md) · [Releasing](RELEASING.md) · [Security and privacy](SECURITY.md) · [Rust workspace](rust/README.md) · [Mobile companion](mobile/README.md)

[Code of conduct](CODE_OF_CONDUCT.md) · [Support](SUPPORT.md) · [AI policy](AI_POLICY.md) · [Changelog](CHANGELOG.md)

## Support development

Neutrafi is free, open-source software maintained independently. If you would like to fund ongoing work, please consider sponsoring via [GitHub Sponsors (`Kallz02`)](https://github.com/sponsors/Kallz02). Sponsorship helps cover Apple Developer notarization, test hardware for macOS, Windows and Linux, and measurement microphones.

## License

Copyright © 2026 Neutrafi contributors. Licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (`AGPL-3.0-only`). The protocol crate `nf-remote-proto` and the mobile companion (`mobile/`) are dual-licensed `MIT OR Apache-2.0`.
