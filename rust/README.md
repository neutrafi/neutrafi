# Neutrafi Rust core

This is the first Rust vertical slice for the Neutrafi migration. It implements
the **global equalizer** from the migration plan, an Equalizer APO-compatible
configuration surface, the **Profile document**, Neutrafi's authored
**Preference target**, and **user-initiated headphone import**.

## Workspace

| Crate | Purpose |
|---|---|
| `crates/nf-eq` | Sample-rate-aware global EQ engine: 10-band graphic EQ, up to 16 parametric bands, preamp, response calculation |
| `crates/nf-apo` | Equalizer APO-compatible parser/exporter for the supported IIR subset |
| `crates/nf-target` | Neutrafi's authored Preference target curve: bass/tilt/treble parametric stages plus a configurable ear-gain placeholder; presets Preference, Flat, Gentle tilt, Bass-forward |
| `crates/nf-profile` | Versioned Profile document (output + correction + EQ + safety + provenance), validation, caps, SHA-256 sidecar references, JSON load/save/migration hook |
| `crates/nf-headphone` | Import user-supplied AutoEQ `ParametricEQ`/`GraphicEQ` or two-column CSV; line-numbered errors, original file SHA-256, no extrapolation |
| `crates/nf-room` | Room-correction offline bench (R0): ESS sweep/deconvolution, synthetic image-source rooms, IR analysis, WAV/REW and mic-calibration import, IIR designer preview, versioned room-profile schema |
| `crates/nf-correction` | Dedicated room and headphone correction stage, before the EQ |
| `crates/nf-devices` | Platform-neutral audio device and per-app audio plumbing |
| `crates/nf-remote-proto` | Neutrafi Remote Protocol v1 wire types (serde only, no networking) |
| `crates/nf-remote-server` | Neutrafi Remote Protocol v1 desktop server: mDNS, pinned TLS, pairing and survey capture |
| `crates/nf-test-support` | Test helpers shared by the crates (development only) |
| `crates/nf-cli` | Offline EQ tools library used by `neutrafi tools`: response curve, WAV processing, APO↔JSON, `profile validate`, `target sample`, `headphone import` |
| `crates/nf-plugin` | Neutrafi Monitor Correction CLAP (built on nice-plug 0.4 from crates.io): desktop-profile loading, correction, trim, preamp, dry/wet, mono and L/R solo |
| `xtask` | `cargo xtask` alias using `nice-plug-xtask` to bundle the CLAP |
| `plugin-wrapper` | CMake project wrapping the built CLAP as VST3 + AUv2 via clap-wrapper |
| `apps/desktop` | `neutrafi` desktop GUI and CLI (Tauri 2 shell; React 19 + TypeScript + Vite + Tailwind/shadcn UI in `ui/`) |
| `crates/nf-audio-macos` | Live macOS tap/aggregate backend + Rust EQ processor + Core Audio measurement backend |
| `crates/nf-audio-windows` | Windows effect setup: installs, backs up, restores and removes `NeutrafiEffect.dll` on each render output (planner and tests on any OS; registry, ACL and service calls on Windows only) |
| `crates/nf-windows-effect` | Windows effect DLL, `NeutrafiEffect.dll`: a COM audio processing object that runs the `nf-live` chain on each render endpoint in `audiodg.exe`, with settings read from and liveness probed in `%ProgramData%\Neutrafi\effect\live\` (no writes there; Windows only, the logic compiles and tests on any OS) |
| `crates/nf-measure` | Platform-neutral room-measurement core: sessions, capture, sweep playback and analysis hand-off |
| `crates/nf-live` | Platform-neutral live audio chain (`LiveChain`): Correction, headroom, EQ, Check, safety limiter and software volume; no Tauri or desktop state |
| `crates/nf-audio-linux` | Live Linux PipeWire backend: takes over the default output, restores it, Rust EQ processor |

## Quick start

The workspace is intentionally usable without Tauri:

```sh
cd rust
cargo test -p nf-eq -p nf-apo -p nf-target -p nf-profile -p nf-headphone -p nf-room -p nf-cli
cargo run -p neutrafi-desktop -- tools response --config fixtures/global-eq.apo --points 32
cargo run -p neutrafi-desktop -- tools process-wav --config fixtures/global-eq.apo \
  --input input.wav --output equalized.wav
cargo run -p neutrafi-desktop -- tools profile validate fixtures/profiles/example-profile.json
cargo run -p neutrafi-desktop -- tools target sample --bass 6 --tilt -6 --treble 0 --points 32
cargo run -p neutrafi-desktop -- tools headphone import fixtures/headphones/synthetic-parametric.txt \
  --name "My HD 600" --out /tmp/my-hd600-profile.json
cargo run -p neutrafi-desktop -- status
cargo run -p neutrafi-desktop -- output next
```

The desktop binary is `neutrafi`. It opens the app with no arguments and runs the
CLI subcommands before Tauri or GTK starts. The CLI talks to the running app over
its own local control socket (`docs/protocol/CONTROL_IPC.md`), separate from the
plugin endpoint, and starts the app hidden in the tray when no copy is running.
See the website's command-line guide for every command.

Desktop UI:

```sh
cd rust/ui
npm install
npm run typecheck && npm test && npm run lint && npm run build
npm run tauri:dev
```

The desktop shell persists profiles through `nf-profile` under the Tauri app
data directory (`profiles/<id>.json` plus `active.json`), samples the
Preference target through `target_sample` (`nf-target`) and imports user
headphone files through `headphone_import` / `headphone_import_text`
(`nf-headphone`). Command errors are `{ code, message, line? }`. The browser
mock keeps an in-memory profile store and parser so `npm run dev` works without
Tauri.

On this machine cargo cannot write `~/.cargo`; use a writable Cargo home:

```sh
cargo test -p nf-eq
```

### Monitor Correction plugin

The DAW plugin is a CLAP built on nice-plug 0.4 from crates.io, with the
VST3 feature off; VST3 and AUv2 are produced by wrapping that CLAP with
clap-wrapper by choice (see
[`crates/nf-plugin/README.md`](crates/nf-plugin/README.md) for the licence
rationale and realtime contract).

```sh
cd rust
cargo xtask bundle nf-plugin --release
# optional VST3 + AUv2 (macOS, Xcode, CMake >= 3.21, network)
scripts/build-plugin.sh
```

Outputs: `target/bundled/Neutrafi Monitor Correction.clap`,
`target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3` and
`...component`. The wrappers embed the CLAP; `scripts/build-plugin.sh
--install` copies all three into `~/Library/Audio/Plug-Ins`.

## Filter model

The engine uses RBJ biquads and the Equalizer APO IIR vocabulary:

`PK` (peaking), `LS`/`HS` (shelves), `LP`/`HP` (passes), `NO` (notch),
`BP` (band-pass), `AP` (all-pass).

- 48 kHz/44.1 kHz/etc. coefficients are rebuilt per sample rate.
- Graphic bands are 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz, Q 1.0.
- Parametric bands support Both/Left/Right routing and 0.1–18 Q.
- Preamp is applied before filters.
- The engine on its own clips at ±1.0, so that no output is invalid. The desktop
  chain leaves that clip out and ends in a limiter instead. The UI suggests a
  preamp from the real peak of correction, target and EQ together.
- `response_db` is evaluated in f64 so low-frequency shelves do not lose
  precision.

## APO subset

Supported lines:

```text
Preamp: -6.0 dB
GraphicEQ: 31 0; 62 1.5; ...; 16000 0.5
Filter: ON PK Fc 1000 Hz Gain -3.0 dB Q 1.0
Filter: ON LS Fc 100 Hz Gain 3.0 dB Q 0.707
Filter: ON HS Fc 10000 Hz Gain -2.0 dB Q 0.707
Filter: ON LP Fc 20000 Hz Q 0.707
Filter: ON HP Fc 30 Hz Q 0.707
Filter: ON NO Fc 60 Hz Q 5
Filter: ON BP Fc 1000 Hz Q 2
Filter: ON AP Fc 1000 Hz Q 0.7
Channel: L | R | L R | Both
```

`GraphicEQ` accepts arbitrary points and interpolates them onto the 10 ISO
bands. An export writes each graphic band as a `Filter` line under the comment
`# Graphic bands`, because Equalizer APO draws a `GraphicEQ` line differently;
an import of such a file sets the ten sliders again. Unsupported Equalizer APO features (Convolution, VST, Delay, Copy,
Includes) are intentionally rejected, not silently ignored.

## Profile document

A Profile is the recall unit: `output` binding, `correction` (none, headphone,
or a room reference), `eq` (the target), `safety`, `latencyMode` and
`provenance`. It is versioned JSON (`schemaVersion: 1`) with a migration hook;
newer versions are rejected, never silently reinterpreted. Room data is a
relative path plus SHA-256; profiles never store absolute paths or audio blobs.
Correction gains are capped at **+6 dB boost / −12 dB cut**; the EQ, which
belongs to an output and not to a Profile, keeps the engine's ±24 dB limits.
Unknown top-level fields are preserved on save.

The full schema and validation rules are documented in
`crates/nf-profile/src/lib.rs`; `fixtures/profiles/example-profile.json` is a
valid synthetic example.

## Preference target

`nf-target` generates Neutrafi's own curve from parametric stages: 105 Hz
low shelf, a 1 kHz-anchored tilt that acts **only above 1 kHz** (−6 dB at
20 kHz by default; flat below 1 kHz with a smooth 1–4 kHz fade-in), a 10 kHz
treble shelf, and a +4 dB broad 3 kHz ear-gain placeholder whose lower skirt is
rolled off below 1 kHz. The complete curve is 0 dB at 1 kHz, so the default
20 Hz response is the ≈+6 dB bass shelf alone rather than the old ≈+11.4 dB
produced by a full-band tilt. The curve contains **no published Harman/AutoEQ
curve points**. The ear-gain magnitude is configurable (`TargetShape`) and
remains pending rig-specific acoustic validation. Slider ranges: bass
−6…+12 dB, tilt −12…+6 dB, treble −6…+6 dB.

## Headphone import (v1 is import-only)

Neutrafi v1 bundles **no headphone profiles**. `nf-headphone` parses a file
the user supplies:

- AutoEQ-style `ParametricEQ.txt` (`Preamp:` plus `Filter N: ON PK|LSC|HSC …`);
  `LSC`/`HSC` map to the engine's `LS`/`HS` vocabulary.
- AutoEQ-style `GraphicEQ.txt`, kept as a response table that ten bands play.
- Two-column `frequency,gain` or `frequency,raw` CSV/text. A raw table is a
  measurement: the correction is its difference to
  `nf_target::headphone_reference_db`. It must cover 1 kHz.

The import stores the file name and exact SHA-256, rejects duplicate or
non-monotonic frequencies, NaN/non-finite values and values outside the
correction caps with line-numbered errors. The first or last point also sets a
band within 4 % of its frequency; beyond that nothing is extrapolated.
`rust/fixtures/headphones/` contains only synthetic Neutrafi-authored test
files; no AutoEQ results are copied.

## Room-correction offline bench (R0)

`crates/nf-room` is the clean, pure-Rust room-correction core. It has no audio
I/O, device access or UI: it takes samples, text files and paths and returns
numbers. The R0 bench is:

```sh
cd rust
cargo test -p nf-room
cargo run -p nf-room --example bench
```

It implements a Farina exponential sine sweep and matched inverse, regularised
FFT deconvolution, deterministic shoebox image-source rooms with per-wall
absorption or an RT60 target (44.1/48/96 kHz, fractional delays, seeded noise),
direct-sound detection, frequency-dependent windowing, 1/3–1/48-octave
smoothing, Schroeder T20/T30 and band RT60, SNR estimation, REW/UMIK-style
microphone calibration (canonical `-response_db`, normalised at 1 kHz, no
extrapolation), mono WAV and REW text import with line-numbered errors, a
1/3-octave deviation scorecard, and a preview of the 16-band minimum-phase IIR
designer with +6/−12 dB caps, at most 0.25 dB of boost above its range and
narrow-null protection. Measured curves have 0 dB at their mean level from
500 Hz to 2 kHz, so one reflection at 1 kHz does not move them.

Room data is a separate versioned document (`schemaVersion: 1`,
`kind: neutrafi.roomProfile`). Sidecars are relative paths plus SHA-256.
Proprietary REW `.mdat`/`.req` and proprietary project files are
deliberately rejected. Tests use only synthetic fixtures under
`fixtures/room/`; no vendor calibration, target curve or room measurement is
included.

## Live macOS path

`crates/nf-audio-macos` contains a small Objective-C shim that creates a private
system tap, a private aggregate and one IOProc, then calls a Rust
`StereoProcessor`. The Tauri app uses it from the **Start system audio** button.

```sh
cargo run -p nf-audio-macos --example probe
cargo run -p nf-audio-macos --example live_eq
```

**Gate:** macOS must grant **System Audio Recording**. The shim is
transitional; the migration plan replaces it with `objc2-core-audio` once the
DSP/UI slice is stable. On Linux,
`crates/nf-audio-linux` runs the live engine on PipeWire and supplies the room
measurement backend; see its README. The Windows `nf-graph` engine remains the
next backend milestone, not part of this slice.

## Verification

```sh
cargo test -p nf-eq -p nf-apo -p nf-target -p nf-profile -p nf-headphone -p nf-room -p nf-cli
cargo test -p neutrafi-desktop
cargo build -p neutrafi-desktop
```

A generated 1 kHz tone through a 10-band +6 dB graphic
EQ produces +6.0 dB at the output (peak 0.1000 -> 0.1995). APO `GraphicEQ` with
arbitrary points is interpolated onto the 10 ISO bands; it is an approximation,
not bit-identical to Equalizer APO's arbitrary-band engine.

Frontend tooling: React 19, TypeScript, Vite, Tailwind CSS, shadcn/ui, ESLint,
Prettier, Vitest, Testing Library, Playwright and the Tauri CLI. Inter, Inter
Tight and JetBrains Mono are self-hosted. `npm run build` writes `ui/dist`,
which is embedded by the Tauri build.

The full local gate is `rust/scripts/test-all.sh` (Rust, TypeScript, component,
Playwright and Tauri build). Install the browser once with
`cd rust/ui && npx playwright install chromium`.

The Windows installer is built on Windows with
`powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1`.
It builds the effect DLL (`nf-windows-effect`), stages it
in the gitignored `apps/desktop/effect/`, builds the UI and runs
`tauri build --config tauri.windows.installer.conf.json` (NSIS only). Plain
`cargo check` and CI do not need the DLL.
