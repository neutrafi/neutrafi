<p align="center"><img src="docs/assets/readme-header.png" alt="Neutrafi: system-wide EQ with room and headphone correction" width="100%"></p>

<h3 align="center">One Correction for everything you play.</h3>

<p align="center">
  Your room and your headphones colour every song, film and mix.<br>
  Neutrafi corrects both, for every app on your computer.
</p>

<p align="center">
  <a href="https://neutrafi.com"><b>Website</b></a> ·
  <a href="https://neutrafi.com/docs/guide/"><b>Guide</b></a> ·
  <a href="#get-neutrafi"><b>Get Neutrafi</b></a> ·
  <a href="https://github.com/neutrafi/neutrafi/discussions"><b>Discussions</b></a>
</p>

<p align="center">
  <a href="https://github.com/neutrafi/neutrafi/actions/workflows/rust.yml"><img src="https://img.shields.io/github/actions/workflow/status/neutrafi/neutrafi/rust.yml?branch=main&label=rust&style=flat&color=1c1e26&labelColor=0d0f14" alt="Rust CI"></a>
  <a href="https://github.com/neutrafi/neutrafi/actions/workflows/mobile.yml"><img src="https://img.shields.io/github/actions/workflow/status/neutrafi/neutrafi/mobile.yml?branch=main&label=mobile&style=flat&color=1c1e26&labelColor=0d0f14" alt="Mobile CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-1c1e26?labelColor=0d0f14" alt="License: AGPL-3.0-only"></a>
  <a href="https://github.com/sponsors/Kallz02"><img src="https://img.shields.io/badge/sponsor-Kallz02-1c1e26?logo=githubsponsors&logoColor=f5f7fb&labelColor=0d0f14" alt="Sponsor on GitHub"></a>
</p>

> [!WARNING]
> **Alpha.** There is no download yet, so you build Neutrafi from source. Hardware compatibility, latency and audio quality are not verified. See [what is tested](DEVICE_COMPATIBILITY.md).

## See it work

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="https://neutrafi.com/docs/guide/measure-your-room/"><img src="docs/assets/calibrate-measure.webp" alt="Measuring a room: set the levels, choose the listening area and capture spots" width="100%"></a>
      <p><b>Measure your room</b><br>Play test sounds, hold the microphone at a few spots around your seat, and Neutrafi designs a Correction for your speakers.</p>
    </td>
    <td width="50%" valign="top">
      <a href="https://neutrafi.com/docs/guide/eq/"><img src="docs/assets/eq-graphic.webp" alt="The EQ page: choose Graphic, raise a fader and set the preamp" width="100%"></a>
      <p><b>Shape it to your taste</b><br>Ten faders, up to 16 parametric bands or a text EQ, on top of the Correction.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="https://neutrafi.com/docs/guide/phone/"><img src="docs/assets/phone-pair.webp" alt="Pairing a phone with a QR code" width="100%"></a>
      <p><b>Use your phone</b><br>Scan a code. Your phone is then the measurement microphone and a remote control.</p>
    </td>
    <td width="50%" valign="top">
      <a href="https://neutrafi.com/docs/guide/tray/"><img src="docs/assets/tray-tabs.webp" alt="The tray window with its Sound, Apps and Device tabs" width="100%"></a>
      <p><b>Keep it at hand</b><br>Volume, bypass, a level for each app and your output, from the tray.</p>
    </td>
  </tr>
</table>

These clips show the app's own interface with demo data. The [guide](https://neutrafi.com/docs/guide/) shows every task this way, step by step.

## What you get

- **Speakers that fit your room.** Measure 5 to 15 spots, choose the sound you want to correct toward, and hear before and after at the same loudness. Verify then measures the result at your seat.
- **Headphones with their own Correction.** Import an AutoEQ-style or CSV file for your model. Neutrafi bundles none.
- **The right sound on every output.** Speakers and headphones each keep their own Correction, Target and EQ. Switch the output and the sound switches with it.
- **A mixer for your apps.** Set a level or a mute for each app. On macOS, also lower the others during a call or leave an app out.
- **The same Correction in your DAW.** The Monitor Correction plugin loads your Profile: CLAP on all systems, VST3 and AUv2 on macOS.
- **The original sound, one key away.** Hold `B` to compare at any time.
- **Control from anywhere.** The tray, system-wide shortcuts, your phone, or the [`neutrafi` command](https://neutrafi.com/docs/guide/cli/).

## Private by design

No account, no telemetry and no cloud. Your music is processed in memory and never uploaded. Room recordings stay on your computer, and you can clear them at any time. Your phone talks to your computer directly, over an encrypted connection. [Read more](https://neutrafi.com/docs/guide/privacy/).

## Get Neutrafi

| Your system | You need | Steps |
| --- | --- | --- |
| **macOS** | 14.2 or newer | [Install on macOS](https://neutrafi.com/docs/guide/install/#install-on-macos) |
| **Windows** | Windows 11 | [Install on Windows](https://neutrafi.com/docs/guide/install/#install-on-windows) |
| **Linux** | PipeWire | [Install on Linux](https://neutrafi.com/docs/guide/install/#install-on-linux) |

Then follow [Get started](https://neutrafi.com/docs/guide/): five steps from the first launch to your own sound. If something does not work, see [Troubleshooting](https://neutrafi.com/docs/guide/troubleshooting/) or [ask in Discussions](https://github.com/neutrafi/neutrafi/discussions).

## Help build it

Neutrafi is a Rust audio core with a Tauri and React desktop app, a CLAP plugin and an Expo phone app. [Contributing](CONTRIBUTING.md) tells you how to start, [Building](BUILDING.md) how to run it, and [Architecture](ARCHITECTURE.md) how it fits together. Hardware tests help most right now: [see what is missing](DEVICE_COMPATIBILITY.md).

More: [Changelog](CHANGELOG.md) · [Realtime rules](REALTIME_AUDIO.md) · [Rust workspace](rust/README.md) · [Phone app](mobile/README.md) · [Releasing](RELEASING.md) · [Security](SECURITY.md) · [Support](SUPPORT.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [AI policy](AI_POLICY.md)

## Support development

Neutrafi is free, open-source software maintained independently. If you would like to fund ongoing work, please consider sponsoring via [GitHub Sponsors (`Kallz02`)](https://github.com/sponsors/Kallz02). Sponsorship helps cover Apple Developer notarization, test hardware for macOS, Windows and Linux, and measurement microphones.

## License

Copyright © 2026 Neutrafi contributors. Licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (`AGPL-3.0-only`). The protocol crate `nf-remote-proto` and the mobile companion (`mobile/`) are dual-licensed `MIT OR Apache-2.0`.
