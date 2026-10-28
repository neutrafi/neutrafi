# Neutrafi Rust core

This is the first Rust vertical slice for the Neutrafi migration. It implements
the **global equalizer** from the migration plan and an Equalizer APO-compatible
configuration surface.

## Workspace

| Crate | Purpose |
|---|---|
| `crates/nf-eq` | Sample-rate-aware global EQ engine: 10-band graphic EQ, up to 16 parametric bands, preamp, response calculation |
| `crates/nf-apo` | Equalizer APO-compatible parser/exporter for the supported IIR subset |
| `crates/nf-cli` | `nf-eq` CLI: response curve, WAV processing, APO↔JSON |
| `apps/desktop` | Tauri 2 shell; React 19 + TypeScript + Vite + Tailwind/shadcn UI in `ui/` |
| `crates/nf-audio-macos` | Live macOS tap/aggregate backend + Rust EQ processor |

## Quick start

The workspace is intentionally usable without Tauri:

```sh
cd rust
cargo test -p nf-eq -p nf-apo -p nf-cli
cargo run -p nf-cli -- response --config fixtures/global-eq.apo --points 32
cargo run -p nf-cli -- process-wav --config fixtures/global-eq.apo \
  --input input.wav --output equalized.wav
```

Desktop UI:

```sh
cd rust/ui
npm install
npm run typecheck && npm test && npm run lint && npm run build
npm run tauri:dev
```

On this machine cargo cannot write `~/.cargo`; use a writable Cargo home:

```sh
CARGO_HOME=/tmp/nf-cargo cargo test -p nf-eq
```

## Filter model

The engine uses RBJ biquads and the Equalizer APO IIR vocabulary:

`PK` (peaking), `LS`/`HS` (shelves), `LP`/`HP` (passes), `NO` (notch),
`BP` (band-pass), `AP` (all-pass).

- 48 kHz/44.1 kHz/etc. coefficients are rebuilt per sample rate.
- Graphic bands are 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz, Q 1.0.
- Parametric bands support Both/Left/Right routing and 0.1–18 Q.
- Preamp is applied before filters.
- A hard ±1.0 safety clip prevents invalid output; the UI offers suggested
  headroom (`-max boost`) and should be used before relying on the clip.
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
bands. Unsupported Equalizer APO features (Convolution, VST, Delay, Copy,
Includes) are intentionally rejected, not silently ignored.

## Live macOS path

`crates/nf-audio-macos` contains a small Objective-C shim that creates a private
system tap, a private aggregate and one IOProc, then calls a Rust
`StereoProcessor`. The Tauri app uses it from the **Start system audio** button.

```sh
CARGO_HOME=/tmp/nf-cargo cargo run -p nf-audio-macos --example probe
CARGO_HOME=/tmp/nf-cargo cargo run -p nf-audio-macos --example live_eq
```

**Gate:** macOS must grant **System Audio Recording**, and Core Audio can wait
for the first tapped frame when the system is idle. Start playback before
pressing Start. The shim is transitional; the migration plan replaces it with
`objc2-core-audio` once the DSP/UI slice is stable. The Windows/Linux
`nf-graph` engine remains the next backend milestone, not part of this slice.

## Verification

```sh
CARGO_HOME=/tmp/nf-cargo cargo test -p nf-eq -p nf-apo -p nf-cli
CARGO_HOME=/tmp/nf-cargo cargo test -p neutrafi-desktop
CARGO_HOME=/tmp/nf-cargo cargo build -p neutrafi-desktop
```

Current tests: 33 core tests (15 EQ, 13 APO, 5 CLI) + 3 desktop tests + 9
frontend component tests + 8 Playwright E2E/accessibility tests. A generated 1 kHz tone through a 10-band +6 dB graphic EQ
produces +6.0 dB at the output (peak 0.1000 -> 0.1995). APO `GraphicEQ` with
arbitrary points is interpolated onto the 10 ISO bands; it is an approximation,
not bit-identical to Equalizer APO's arbitrary-band engine.

Frontend tooling: React 19, TypeScript, Vite, Tailwind CSS, shadcn/ui, ESLint,
Prettier, Vitest, Testing Library, Playwright and the Tauri CLI. IBM Plex Sans
and IBM Plex Mono are self-hosted. `npm run build` writes
`ui/dist`, which is embedded by the Tauri build.


The full local gate is `rust/scripts/test-all.sh` (Rust, TypeScript, component,
Playwright and Tauri build). Install the browser once with
`cd rust/ui && npx playwright install chromium`.
