# Neutrafi

An open-source macOS monitor controller. Where Core Audio exposes a writable device master volume, the primary percentage slider and intercepted volume keys control that shared output level. A separate Neutrafi processing percentage controls only audio routed through its software tap; advanced routes support custom channel pairs and groups.

This repository contains a working development application targeting macOS 14.2+, implemented in Swift 6 with a small C realtime engine. It is an alpha: public-release qualification, real multi-interface testing, Developer ID signing and notarization are still required. See [implementation status](the project status).

## Build and run

```sh
bash scripts/test.sh
bash scripts/build-app.sh
open dist/Neutrafi.app
```

Full Xcode is recommended and is required for the XCTest suite and App Intents metadata. Compatible Command Line Tools may build the core application. No external package dependencies or virtual audio driver are installed.

On first launch, Neutrafi scans for outputs. Choose one in the menu or Settings → Outputs; its default stereo route is created automatically. The **Device volume** percentage uses the output’s Core Audio master scalar when that control is readable and writable. It affects every app on that physical device, and Neutrafi confirms before the first write. Devices without a verified master control show that hardware volume is unavailable.

The separate **Neutrafi processing level** is a signal-amplitude percentage for audio routed through its tap; the default cap is unity (100% amplitude, 0 dB), and can be lowered in Settings to keep processed audio below unity. It does not change hardware volume, perceived loudness, or native playback restored after processing stops. EQ and calibration trims remain in dB; processed peaks are dBFS. Processing starts disabled. Enabling it explains that macOS may ask for System Audio Recording access; this enables live in-memory processing and does not start a file recording. Accessibility is optional for intercepting hardware volume/mute keys and replacing the native HUD. The custom HUD can temporarily take focus and return it to the app you were using; this behavior can be disabled in Settings. Hardware sample-rate changes are explicit and affect every app using the device.

The volume display appears in the top-right by default; choose **Settings → General → Volume display position** to center it instead. **Preview volume display** shows the current level without changing audio or hardware settings.

## Included

- Automatic output discovery and macOS-output following, plus advanced named routes across arbitrary channel pairs, remembered levels, calibration trims, per-route balance and stereo/swap/single-channel modes.
- 10-band graphic EQ with preamp, 16-band parametric EQ, and imported headphone correction profiles, all switchable without restarting audio. An always-on limiter ceilings the mix at full scale.
- Realtime spectrum of the processed mix and processed-mix WAV capture.
- Whole-system presets with import/export, opt-in automatic device switching, recordable preset shortcuts, and Shortcuts actions.
- Per-application volume and mute: each listed app gets its own private tap, so one app can be turned down without touching the rest of the mix. Levels are live and attenuation-only.
- Smooth volume/mute changes and fade-out/switch/fade-in routing.
- F10/F11/F12 interception when macOS permits it; editable global shortcuts with independent conflict reporting.
- Mono, 150 Hz Linkwitz–Riley Bass Focus, and 60 Hz high-pass/200 Hz shelf Bass Night.
- Menu-bar controls with separate shared Device volume/mute and Neutrafi software level, peak readout, a focus-aware custom HUD, settings and launch-at-login integration.
- Bundle-ID process exclusions for DAWs (an excluded app always bypasses per-app volume), device recovery, sleep/wake handling and local diagnostics.
- Experimental multi-device groups using private aggregates, a clock master and drift correction. Group devices must already share a sample rate.
- Offline stress probe, model/DSP/coordinator tests, CI, app packaging and notarization scripts.

The app has no network client, account, telemetry or cloud dependency. Audio stays in memory unless you explicitly start a local WAV recording. Recording captures the processed stereo mix before destination-specific volume, balance and channel mapping; it may be louder than your monitoring output. Recording ends on route/session changes, disable, sleep or quit, and reports buffer overflow. Physical input buffers are never processed or recorded. Quitting or stopping the tap restores unprocessed macOS playback, which may be louder than the attenuated signal. Set physical monitor gain accordingly.

```sh
swift run neutrafi-audio-probe devices --json
swift run neutrafi-audio-probe stress
```

The stress probe processes generated samples in memory through the actual C callback: 10,000 gain updates, 1,000 DSP state updates, 1,000 destination-gain updates and 1,280,000 stereo source frames. It checks finite output, continuity, channel mapping and silence on unused channels. This is not a hardware drift or dropout test.

## Documentation

[Architecture](ARCHITECTURE.md) · [Realtime rules](REALTIME_AUDIO.md) · [Building](BUILDING.md) · [Hardware qualification](DEVICE_COMPATIBILITY.md) · [Contributing](CONTRIBUTING.md) · [Releasing](RELEASING.md) · [Security/privacy](SECURITY.md)

## License

Copyright © 2026 Neutrafi contributors. Licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (AGPL-3.0-only). Neutrafi independently implements monitor-control functionality; it does not include VolumeKeys code, branding or assets.
