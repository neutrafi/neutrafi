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
| `apps/desktop` | Tauri 2 shell + static EQ UI (see `ui/`) |
| `crates/nf-audio-macos` | Minimal live macOS tap/aggregate backend (work in progress; optional) |

## Quick start

The workspace is intentionally usable without Tauri:

```sh
cd rust
cargo test -p nf-eq -p nf-apo -p nf-cli
cargo run -p nf-cli -- response --config fixtures/global-eq.apo --points 32
cargo run -p nf-cli -- process-wav --config fixtures/global-eq.apo \
  --input input.wav --output equalized.wav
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

## Current boundary

This slice is the EQ engine, APO compatibility, CLI and Tauri control surface.
The live system-audio backend is being ported separately; the long-term plan
keeps the macOS synchronized tap/aggregate path and uses the shared Windows/Linux
`nf-graph` engine. Until that backend is integrated, the Tauri UI previews the
response curve but does not process system audio.
