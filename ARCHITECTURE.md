# Architecture

Neutrafi is a Rust workspace (`rust/`) with a Tauri desktop shell, a React UI, a DAW plugin and a separate phone companion (`mobile/`). Product signal path: Apps → Correction → EQ → Safety (stereo-linked peak limiter and clip) → Output.

```text
React UI (rust/ui)  ⇄  Tauri commands (rust/apps/desktop)
                              │
   nf-profile · nf-target · nf-headphone · nf-apo      (documents, import/export)
   nf-room · nf-correction                             (measurement analysis, correction stage)
   nf-live                                             (live audio chain: Correction, EQ, Check, limiter, software volume)
   nf-measure                                          (room measurement core, platform-neutral)
   nf-eq                                               (filter engine, shared with the plugin)
   nf-devices                                          (device and per-app audio service)
   nf-audio-macos                                      (Core Audio tap and measurement backend)
   nf-audio-linux                                      (PipeWire live engine and room measurement backend, Linux: takeover, sink volume, app moves, restart recovery)
   nf-remote-server ⇄ nf-remote-proto ⇄ mobile/        (phone companion, local network)
   nf-plugin → plugin-wrapper (VST3, AUv2)             (DAW monitor correction)
```

## Crates

Each crate has a one-line purpose in `rust/README.md`. The ones that shape the design:

- `nf-eq` owns the filter model (RBJ biquads, Equalizer APO vocabulary). The desktop and the plugin use the same coefficients.
- `nf-correction` owns the dedicated Correction stage, so room and headphone correction never leak into the user's EQ. Parameter changes cross to the audio thread as an immutable fixed-size bank through a lock-free triple buffer. In the desktop app the Correction switch is the main switch: it is one app-level state that no Profile holds or changes, and with it off, or during Bypass, the user's EQ is out of the sound too. `CorrectionControl` owns the switch and the EQ and keeps both in `sound.json`, so they come back after a restart.
- `nf-live` is the live audio chain, `LiveChain`: Correction, headroom, EQ, Check, the safety limiter and software volume. It has no Tauri or desktop dependency, so any host can run the same chain. The desktop keeps the code that builds its packets from user settings and app state. The whole chain can also be rebuilt from `LiveParams`, a plain settings value that `build_live_chain` turns into a running chain at any sample rate; the Windows engine uses it.
- `nf-profile` is the versioned Profile document: output binding, correction, EQ, safety and provenance. Newer schema versions are rejected, not reinterpreted. Correction is capped at +6 dB boost and −12 dB cut.
- `nf-devices` is the platform-neutral device service. macOS has a real backend, Windows uses the MMDevice and endpoint-volume APIs, and Linux uses PipeWire or PulseAudio through `pactl`. Per-app level and mute use private process taps on macOS 14.4 and newer (up to 200 %), the per-stream volume of the sound server on Linux (up to 150 %) and the volume mixer on Windows (up to 100 %). Ducking and exclusions need the macOS taps, and only macOS and Linux can set the output sample rate; on Linux a change writes a WirePlumber config rule and restarts the sound server. A backend returns an explicit Unsupported error for what it cannot do, so the UI states the limitation instead of pretending a control worked.
- `nf-audio-windows` sets up the Windows effect: an unsigned COM APO, `NeutrafiEffect.dll`, that Windows loads into `audiodg.exe` on each render output. The installer runs `neutrafi effect setup` after install and `effect remove` before uninstall. Setup backs up each output's settings, and removal restores them exactly. The planner, backup format and rollback are tested with an in-memory host; the registry, ACL and service calls are compiled for Windows but not verified on hardware.
- `nf-windows-effect` builds that DLL. It runs the `nf-live` chain on the render endpoint it was initialised for, and follows the app: the app is meant to write the endpoint's settings to `%ProgramData%\Neutrafi\effect\live\<endpoint>.json` and hold `live\<endpoint>.lock` open while it runs. The DLL reads the settings and probes the lock with no-follow opens, and never creates, truncates, renames or writes a file in `live\`, because every local user can write there and the DLL runs as LOCAL SERVICE. With no usable settings, or no app, it passes sound through unprocessed. The app side (writer and lock holder) is not in this change, so the DLL currently always passes through. Its logic, COM layer and in-process tests are Windows-only or compiled for Windows; they have not been run on Windows hardware.
- `nf-audio-macos` creates a private system tap, a private aggregate and one IOProc that calls a Rust stereo processor. It also supplies the Core Audio backend for room measurement, which suspends the live tap while a measurement runs and restores it afterwards. See `rust/crates/nf-audio-macos/README.md`.
- `nf-measure` is the platform-neutral room-measurement core: sessions, capture, sweep and click playback, and the analysis hand-off. It builds on every OS, and each platform installs a backend at startup. See `rust/crates/nf-measure/README.md`.

## Desktop shell

The desktop binary is `neutrafi`: with no arguments it opens the Tauri app, and with a subcommand it runs the CLI before Tauri or GTK starts. The CLI's queries and actions go through the app's own local control socket (JSON Lines, documented in `docs/protocol/CONTROL_IPC.md`), separate from the plugin endpoint. One `Action` enum with stable ids backs the CLI and system-wide shortcuts; actions call the same shared functions as the Tauri commands so the UI, tray and volume display update through the existing events. Shortcuts from `[shortcuts]` register through `global-hotkey` on macOS, Windows and Linux X11, and through the XDG GlobalShortcuts portal on Linux Wayland with its reported trigger. Launch at login uses the autostart login item with `--hidden`, and the app data folder remembers the last applied value so a login item switched off in the system settings stays off. If the app is not running, most commands start it hidden in the tray and wait for the socket; an existing copy is asked to show its window instead of starting a second app. Offline EQ file tools live in the `nf-cli` library and are exposed as `neutrafi tools`.

Tauri commands return `{ code, message, line? }` errors. User preferences live in one hand-editable TOML file (`config.toml`: `$XDG_CONFIG_HOME/neutrafi/` or `~/.config/neutrafi/` on Linux and macOS, `%APPDATA%\neutrafi\` on Windows, `NEUTRAFI_CONFIG` overrides). A Rust module validates it, saves only changed values with `toml_edit`, rereads the file before saving, watches the resolved target's folder, and keeps the last good settings when the file is invalid. Profiles and constantly changing state persist under the app data directory (`profiles/<id>.json` plus `active.json`, the Correction switch and EQ in `sound.json`, routes, per-app levels, active Profile and route). The UI also runs in a browser against an in-memory mock, which is how the Playwright E2E tests run.

## Phone companion

`nf-remote-server` advertises over mDNS, serves WebSocket over TLS with a self-signed identity whose fingerprint travels in the pairing QR, and stores only hashes of pairing tokens. It is off by default. `nf-remote-proto` is the MIT OR Apache-2.0 message model shared with `mobile/`. The phone is a controller and a microphone: no desktop audio is streamed to it. Specification: `docs/protocol/LOCAL_PROTOCOL.md`.

## Plugin

`nf-plugin` is a CLAP built on nice-plug 0.4 from crates.io, with the VST3 feature off; VST3 and AUv2 come from wrapping the CLAP with clap-wrapper by choice. Heavy work, such as the filter bank and the response graph, runs on a worker thread, never in `process()`. The plugin reads the desktop profile store files itself (`profiles/<id>.json` and `active.json`). The local endpoint in `docs/protocol/PLUGIN_IPC.md` carries only desktop status and the disable-systemwide action, not profiles.

## Live macOS audio path

One private tap, one private aggregate and one IOProc, so Core Audio keeps capture and render on one clock. The processor the IOProc calls wraps `LiveChain` from `nf-live`. Stopping the tap restores unprocessed system playback, which can be louder than the attenuated signal. System Audio Recording permission is required. The Windows graph engine is a planned backend, not implemented.

## Live Linux audio path

`nf-audio-linux` takes over the default output through the PipeWire session manager. A `neutrafi` Audio/Sink receives the applications' audio, and a `neutrafi-output` stream, triggered by that sink's capture callback, plays the processed signal into the real device. The engine writes the previous default and the stream pins it changes to a restore file before changing them, follows user default changes and device removal, and restores the default and live stream pins on stop or after a crash. Stored and compared names use the base name without a WirePlumber `.N` suffix and resolve to the current node name only when talking to PipeWire. The `neutrafi` sink shows the device volume: a change made on it goes back to the caller, which sets the device, and the sink adds no gain of its own. While running, applications' playback streams are pinned to `neutrafi` through the `default` metadata (encoded streams stay on their device; a stream the user moves away keeps its new route on stop), and the engine reconnects its streams and takes the default back after a WirePlumber restart on 0.4 and 0.5. Both streams share one node group, as PipeWire's module-loopback does, so they run in the output device's cycle. Dropout counters count underruns and caught processor panics; there is no overload count, because PipeWire streams expose no xrun count. The desktop app runs it as its Linux live engine and installs its room measurement backend. A processing test checks the corrected signal on a private PipeWire. See `rust/crates/nf-audio-linux/README.md`.
