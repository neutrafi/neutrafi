# Neutrafi Monitor Correction

`nf-plugin` is the DAW monitor-correction plugin: a stereo CLAP built on
[nih-plug](https://github.com/robbert-vdh/nih-plug) that reuses the filter model
and RBJ coefficients from [`nf-eq`](../nf-eq/src/lib.rs).

The public product name is **Neutrafi Monitor Correction**. It intentionally
contains no "VST": VST3 is a descriptive format name only, and no VST logo is
used. AAX and JUCE are out of scope for v1
([`product brief`](../../../the product brief) §1a,
[`licence policy`](../../../the licence policy) §C).

## Formats

| Format | How it is produced | Status |
|---|---|---|
| **CLAP** | Native `nih_export_clap!` | Built and validated |
| **VST3** | `clap-wrapper` v0.17.0 over the CLAP, VST3 SDK 3.8.0 | Built and pluginval-clean |
| **AUv2** | `clap-wrapper` v0.17.0 over the CLAP, AudioUnitSDK 1.1.0 | Built and `auval`-clean |
| AAX / AUv3 / standalone | — | Out of v1 scope |

nih-plug's **native VST3 export is deliberately disabled**. That exporter links
`vst3-sys` (GPL-3.0) and would duplicate the wrapper path. The shipping stack is
the one in [`licence policy`](../../../the licence policy)
§C.4: nih-plug (ISC) → CLAP → clap-wrapper (MIT) → VST3 SDK ≥ 3.8.0 (MIT) and
AudioUnitSDK (Apache-2.0). `nih_plug` is therefore declared with
`default-features = false` in `Cargo.toml`.

## Signal path and parameters

```text
input
  -> non-finite/subnormal sanitisation
  -> preamp (auto-headroom)
  -> correction filter bank (wet) mixed with preamped dry
  -> output trim
  -> mono fold-down
  -> solo L/R
  -> non-finite/subnormal output guard
```

**Bypass** and **Correction enabled = off** are bit-exact pass-throughs of the
host buffers. They short-circuit before preamp, trim, mono and solo, which is
why the two states compare equal in the tests. Monitor tools therefore apply
only while correction is active.

| Parameter ID | Name | Range / default | Notes |
|---|---|---|---|
| `corr` | Correction enabled | on | Off is a bit-exact pass-through |
| `bypass` | Bypass | off | Independent of `corr`; bit-exact |
| `trim` | Output trim | −24…+12 dB, 0 | Applied after correction/monitoring |
| `preamp` | Preamp / auto-headroom | −24…+12 dB, 0 | Applied before correction |
| `latmod` | Latency mode | ZeroLatency | `Balanced`/`LinearPhase` are reserved and currently fall back to zero-latency |
| `drywet` | Dry/wet | 0…100 %, 100 | 100 % = fully corrected |
| `mono` | Mono check | off | `0.5 × (L + R)`, same fold-down as `CRealtime` |
| `solo` | Solo | off | Off / Solo left / Solo right |

The plugin has no GUI yet; every control is a host parameter. It reports
**0 samples of latency** in every latency mode because only the zero-latency
engine exists today. The other modes are accepted so sessions can store a
future choice; selecting them logs one warning during initialization and uses
the zero-latency path.

## Correction state

There is no "path" parameter. The correction is a portable JSON document stored
with the plugin state (nih-plug `#[persist = "correction-json"]`), so a session
reopens on another machine without sidecar files. The default is flat. A
document looks like this:

```json
{
  "schemaVersion": 1,
  "kind": "neutrafi.correction",
  "eq": {
    "enabled": true,
    "preampDb": 0.0,
    "graphic": { "enabled": true, "bandsDb": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
    "parametric": {
      "enabled": true,
      "bands": [
        {
          "enabled": true,
          "kind": "peaking",
          "frequencyHz": 1000.0,
          "gainDb": -3.0,
          "q": 1.0,
          "channel": "both"
        }
      ]
    }
  }
}
```

A bare `nf-eq::GlobalEq` JSON object is also accepted for hand-edited/imported
files. Invalid JSON, an unknown `kind`/`schemaVersion`, or an invalid filter set
is rejected on the control thread and the plugin falls back to flat rather than
publishing a partially valid bank. v1 ships **no built-in headphone profiles**
(import-only per BRIEF §1a).

## Realtime contract

`process()` is allocation-free, lock-free, log-free and I/O-free:

- The correction is compiled off the audio thread into a fixed-size,
  `Copy` [`CorrectionBank`](src/processor.rs) (26 stages max: 10 graphic + 16
  parametric). The audio thread receives it through a small SPSC triple buffer
  ([`src/triple.rs`](src/triple.rs)); adopting a new bank is two atomic
  operations plus a fixed-size copy.
- Filter state lives in a fixed `[[BiquadState; 2]; 26]` array. `reset()` and
  bank adoption zero it in place; nothing is allocated.
- Inputs are sanitised before the recursive filters, so a NaN/infinity cannot
  poison filter state. State and outputs are flushed to zero below
  `f32::MIN_POSITIVE`, and any non-finite intermediate resets that stage's
  state.
- Parameters are read once per block as atomics. Bypass/disabled early-outs
  touch no samples.
- `LatencyMode::latency_samples()` always returns 0; `initialize()` calls
  `context.set_latency_samples(0)`.

The triple buffer keeps the fresh flag in the same atomic word as the back
index. A separate flag has a real publish-between-check-and-swap race that can
recycle an older slot; the unit test `every_slot_handoff_is_observed_under_contention`
exercises the fixed version.

## Building

Cargo cannot write `~/.cargo` in this environment; use a writable home:

```sh
cd rust
export CARGO_HOME=/tmp/nf-cargo

# CLAP only
cargo xtask bundle nf-plugin --release
# equivalent without the alias in rust/.cargo/config.toml:
# cargo run -p xtask -- bundle nf-plugin --release
```

Result: `rust/target/bundled/Neutrafi Monitor Correction.clap`.

The VST3 and AUv2 wrappers need macOS, Xcode/Command Line Tools, CMake ≥ 3.21
and network access for the pinned SDK downloads:

```sh
rust/scripts/build-plugin.sh
# or manually:
cmake -S rust/plugin-wrapper -B rust/target/plugin-wrapper \
  -DCMAKE_BUILD_TYPE=Release \
  -DCLAP_BUNDLE="$PWD/rust/target/bundled/Neutrafi Monitor Correction.clap"
cmake --build rust/target/plugin-wrapper --config Release --parallel
codesign --force --deep --sign - \
  "$PWD/rust/target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3" \
  "$PWD/rust/target/plugin-wrapper/bundled/Neutrafi Monitor Correction.component"
```

Outputs:

```text
rust/target/bundled/Neutrafi Monitor Correction.clap
rust/target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3
rust/target/plugin-wrapper/bundled/Neutrafi Monitor Correction.component
```

`clap-wrapper` is fetched with `FetchContent` at the pinned tag `v0.17.0`. Its
`CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES` path pins VST3 SDK
`v3.8.0_build_66` and AudioUnitSDK `AudioUnitSDK-1.1.0`. For an offline build,
set `CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES=OFF` and point `VST3_SDK_ROOT` /
`AUDIOUNIT_SDK_ROOT` at local checkouts. CMake 4.x needs
`-DCMAKE_POLICY_VERSION_MINIMUM=3.5` for the VST3 SDK's older CMake files; the
build script passes it.

The wrappers embed the `.clap` in `Contents/PlugIns` and also fall back to the
standard CLAP search paths (`~/Library/Audio/Plug-Ins/CLAP`,
`/Library/Audio/Plug-Ins/CLAP`, `CLAP_PATH`). Install with:

```sh
rust/scripts/build-plugin.sh --install
```

macOS requires the ad-hoc deep signature produced by the script before `auval`
or a DAW will load the bundles. Release builds still need Developer ID signing
and notarisation; that is outside this crate.

## Validation

Run from `rust/` with `CARGO_HOME=/tmp/nf-cargo`:

| Command | Result |
|---|---|
| `cargo test -p nf-plugin` | 27 passed (processing core, JSON state + size guard, params, triple buffer) |
| `cargo test -p nf-eq -p nf-apo` | existing suites pass |
| `cargo clippy -p nf-plugin --no-deps --all-targets -- -D warnings` | clean |
| `cargo clippy -p nf-plugin -- -D warnings` | currently fails on a pre-existing `nf-eq` `clippy::manual_is_multiple_of` lint under Rust 1.98; the plugin itself is clean with `--no-deps` |
| `clap-validator validate "target/bundled/Neutrafi Monitor Correction.clap"` | 30 passed, 4 failed, 10 skipped (see below) |
| `pluginval --validate ".../Neutrafi Monitor Correction.vst3" --strictness-level 5 --skip-gui-tests` | SUCCESS |
| `auval -v aufx mcor OpVo` | PASS after the deep ad-hoc signature; manufacturer `OpVo`, subtype `mcor`, type `aufx` |

`clap-validator` 0.4.1 reports 4 failures (30 passed, 0 warnings, 10 skipped):

- `state-reproducibility-basic`, `-binary` and `-buffered`: after
  `clap_plugin_state.load` nih-plug restores the parameter atomics but does not
  request a host parameter rescan. The validator notices that its cached values
  changed "without a rescan request". This is a nih-plug CLAP wrapper
  limitation, not a DSP or state bug (pluginval's state test passes).
- `state-invalid-random`: CRASHED (SIGABRT) because nih-plug's `ext_state_load`
  trusts an 8-byte state-length prefix and allocates that many bytes before
  validating it. The validator's random 3 × 1 MB chunks produced a request for
  ~1.0 EB, which aborts the process. This is an upstream nih-plug robustness
  issue, not reachable from the audio thread.

### State load safety

Both remaining failures live in nih-plug's CLAP wrapper, at the pinned revision
`de421011f41a6d10fc8c7a6084e4f4dee0143683`, which is also upstream `HEAD`.
`MonitorCorrection` supplies only a `Plugin`/`ClapPlugin` implementation; the
`clap_plugin_state.load` callback is generated by `nih_export_clap!` around
`Wrapper<P>`, so this crate cannot replace it. The two required upstream
changes are:

1. In `Wrapper::ext_state_load`, validate the 8-byte length prefix before
   `Vec::with_capacity(length as usize)` (and cap it, e.g. at 64 MiB).

   ```rust
   let length = u64::from_le_bytes(length_bytes);
   if length > MAX_STATE_BYTES {
       nih_debug_assert_failure!("State buffer length {length} exceeds the limit");
       return false;
   }
   ```

2. After a successful `set_state_inner(&mut state)`, schedule
   `Task::RescanParamValues`. `set_state_inner` only posts
   `Task::ParameterValuesChanged`; the GUI path
   (`set_state_object_from_gui`) already posts the rescan task.

   ```rust
   let success = wrapper.set_state_inner(&mut state);
   if success {
       let task_posted = wrapper.schedule_gui(Task::RescanParamValues);
       nih_debug_assert!(task_posted, "The task queue is full, dropping task...");
   }
   success
   ```

Vendoring nih-plug is not acceptable, and a `[patch]` entry would require a
published fork of this pinned revision, which does not exist. The fixes are
therefore documented rather than applied here.

What this crate **can** guard is its own persisted correction document:
`correction.rs` rejects anything above `MAX_CORRECTION_JSON_BYTES` (64 KiB)
*before* JSON parsing or allocating proportional to the input, with tests for
both the oversized case and the exact-size boundary. That does not change
`state-invalid-random`, because the unsafe allocation happens in the wrapper
before our `#[persist]` string is deserialised.

The 10 skipped tests are for MIDI/note/GUI features this effect does not
implement.

## Known limitations

- No plugin GUI/editor yet; host generic UI only.
- `Balanced` and `LinearPhase` are reserved enum values and currently use the
  zero-latency engine. Latency is always 0.
- The correction is an IIR bank (`nf-eq` vocabulary), not a convolution engine.
- No built-in correction/headphone profiles; v1 is import-only.
- Wrappers are macOS-only in this build; no universal binary, notarisation or
  installer. The CLAP itself is portable.
- AAX and JUCE are intentionally absent; nih-plug's `vst3-sys` exporter is
  intentionally not built.
- AU/VST3 wrappers need a deep ad-hoc (or Developer ID) signature on current
  macOS.

## Licensing

The plugin is **GPL-3.0-or-later**, like the rest of Neutrafi. Third-party
licences and notice texts are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md):

- nih-plug — ISC
- CLAP, clap-wrapper, VST3 SDK ≥ 3.8.0, `{fmt}`, `clap-sys` — MIT
- AudioUnitSDK — Apache-2.0
- `vst3-sys` (GPL-3.0) — **not linked**

**VST is a trademark of Steinberg Media Technologies GmbH.** No VST logo is
used and "VST3" appears only as a descriptive format name.
