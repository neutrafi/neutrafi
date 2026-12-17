# Neutrafi Monitor Correction

`nf-plugin` is the DAW monitor-correction plugin: a stereo CLAP built on
[nih-plug](https://github.com/robbert-vdh/nih-plug) that reuses the filter model
and RBJ coefficients from [`nf-eq`](../nf-eq/src/lib.rs).

The public product name is **Neutrafi Monitor Correction**. It intentionally
contains no "VST": VST3 is a descriptive format name only, and no VST logo is
used. AAX and JUCE are out of scope for v1.

## Formats

| Format | How it is produced | Status |
|---|---|---|
| **CLAP** | Native `nih_export_clap!` | Built and validated |
| **VST3** | `clap-wrapper` v0.17.0 over the CLAP, VST3 SDK 3.8.0 | Built and pluginval-clean |
| **AUv2** | `clap-wrapper` v0.17.0 over the CLAP, AudioUnitSDK 1.1.0 | Built and `auval`-clean |
| AAX / AUv3 / standalone | — | Out of v1 scope |

nih-plug's **native VST3 export is deliberately disabled**. That exporter links
`vst3-sys` (GPL-3.0) and would duplicate the wrapper path. The shipping stack
is: nih-plug (ISC) → CLAP → clap-wrapper (MIT) → VST3 SDK ≥ 3.8.0 (MIT) and
AudioUnitSDK (Apache-2.0). `nih_plug` is therefore declared with
`default-features = false` in `Cargo.toml`.

## Editor

The plugin has a single-panel, resizable editor (decision 12) built with
**`nih_plug_egui`** from the same pinned nih-plug revision. The window opens at
760 × 480 and can be resized down to 600 × 360; it never scrolls horizontally.

**Why egui and not Vizia.** Both adapters live in the pinned nih-plug
repository and both are permissively licensed. egui was chosen because the
response graph is custom immediate-mode painting, egui needs no external style
runtime or asset bundle, and its dependency tree (egui/epaint MIT OR
Apache-2.0, egui-baseview MIT, baseview MIT OR Apache-2.0) is pinned in
`rust/Cargo.lock` and builds offline once fetched. Vizia would add a much
larger style/animation tree for a panel that does not need it.
`nih_plug_egui` itself is ISC, like nih-plug.

The layout is a header (wordmark,
desktop-profile picker, Correction switch, hold-to-bypass, output meter and
latency badge), an optional warning strip, the response graph, one control
panel, and a footer naming CLAP · VST3 · AU. Text is drawn in Inter and
monospace wordmark, numbers and overline labels in JetBrains Mono, both
bundled in `assets/fonts/` with egui's built-in fonts kept as glyph fallback.
The graph draws the
correction-only response, the selected target, their sum (the applied bank)
and the ±2.4 dB target band. It is computed by the profile worker, never in
`process()`.

Controls in the panel: target selector (Profile / Preference / Flat / Custom),
Preference bass and tilt (plus treble for Custom), strength (dry/wet), latency
mode, output trim (a small knob with an editable numeric readout), headroom and
the headroom/clip meter. The target controls are normal host parameters
(`target`, `tbass`, `ttilt`, `ttreb`); the audio thread notices host automation
with an atomic comparison and asks the worker to rebuild the bank.

Appearance lives in plugin state, not in host automation:
`#[persist = "editor-appearance"]` stores the accent preset (the seven Liquid
Glass highlights, Graphite by default, as in `src/theme.rs`), the 0–100 contrast value and
the light/dark peer. `#[persist = "editor-state"]` stores the window size.
Accent derivation follows the tokens contract (≥ 4.5:1 text on accent, ≥ 3:1
UI against the surface); chart series and feedback colours stay fixed.

**Double correction.** The running desktop app reports whether systemwide
correction is active over its local control endpoint (`src/ipc.rs`, protocol
in `docs/protocol/PLUGIN_IPC.md`). The desktop never writes a `systemwide`
flag into `active.json`, which stores only the active profile id.
The plugin still parses an optional `systemwide` field from older or
hand-written pointers. While connected, **Disable systemwide** turns the
desktop Correction switch off; without the endpoint the action opens the
instruction help window. The plugin never silently bypasses itself. All socket
I/O runs on a dedicated background thread.

**Threading.** The editor reads host parameters and a worker-built
`EditorSnapshot` under a short GUI-thread lock; the audio thread never touches
that snapshot. Editor changes are host-parameter writes or a lock-free channel
message to the profile worker. `process()` still only reads parameter atomics,
adopts a published `BankSet` and stores the meter atomics.

## Signal path and parameters

```text
input
  -> dedicated Correction stage (nf-correction; room or headphone bands)
       active: correction preamp + per-channel biquad cascade
       bypassed/off: correction preamp only (A/B level matching)
  -> Tone stage: preamp -> target + user-EQ bank
       wet mixed with preamped post-correction dry
       automatic headroom applied to each branch before the crossfade
  -> output trim
  -> mono fold-down
  -> solo L/R
  -> non-finite/subnormal output guard
```

For profiles, **Bypass** and **Correction enabled = off** both select the
dedicated correction stage's preamp-only path, exactly like the desktop: the
tone/target stage keeps running, so the A/B compares correction at matched
level rather than muting the whole chain. Legacy stored-correction documents
predate the split and contain the whole chain, so their switch and bypass keep
the original bit-exact pass-through; this is why old sessions sound unchanged.

| Parameter ID | Name | Range / default | Notes |
|---|---|---|---|
| `corr` | Correction enabled | on | Off is the level-matched correction preamp; tone keeps running (stored legacy documents are bit-exact) |
| `bypass` | Bypass | off | Independent of `corr`; same preamp-only A/B |
| `trim` | Output trim | −24…+12 dB, 0 | Applied after correction/monitoring |
| `preamp` | Preamp / auto-headroom | −24…+12 dB, 0 | Manual preamp, applied in the tone stage before its filters. Automatic headroom is separate (see below) |

**Automatic headroom** cancels the composite peak of each played branch
(correction cascade, correction graphic, target and user graphic, user
parametric stages and preamps) on a dense log grid from 10 Hz to Nyquist, per
channel, so a full-scale input stays at or below 0 dBFS. The dry, active-wet and
bypass-wet branches each get their own gain, measured on the control thread and
ramped over 10 ms. The two wet gains are applied to their own branch before the
Compare crossfade, so each fades with its branch and the crossfade never
exceeds either branch's safe peak. Because the corrected sound is headroomed as
little as it safely can be, holding Compare may change the level. The gain is
clamped to −48 dB. It is controlled by the profile's `safety.autoGain` (default
on); off restores the pre-headroom output level. Only the correction stage's
own preamp remains when it is off.
| `latmod` | Latency mode | ZeroLatency | `Balanced`/`LinearPhase` are reserved and currently use the same engine, which reports a fixed 24-sample delay |
| `drywet` | Dry/wet | 0…100 %, 100 | 100 % = fully corrected |
| `mono` | Mono check | off | `0.5 × (L + R)`, same fold-down as `CRealtime` |
| `solo` | Solo | off | Off / Solo left / Solo right |
| `target` | Target | Profile | Profile / Preference / Flat / Custom |
| `tbass` | Target bass | +6 dB | Preference low shelf, −6…+12 dB |
| `ttilt` | Target tilt | −6 dB | Tilt at 20 kHz, −12…+6 dB |
| `ttreb` | Target treble | 0 dB | Custom 10 kHz shelf, −6…+6 dB |

Every processing control is also a host parameter; the editor is an additional
front end. The plugin reports **24 samples of latency** in every latency mode:
the dedicated correction stage's Kaiser-windowed sinc delay line. Both channels
carry the same fixed bulk latency, so their relative alignment stays exact, and
the reported value is 0.54 ms at 44.1 kHz and 0.50 ms at 48 kHz. Alignment
remains active during correction bypass so A/B compares EQ at matched timing.
The other modes are accepted so sessions can store a future choice; selecting
them logs one warning during initialization and uses the same engine.

## Dry/wet topology

`drywet` mixes the dry branch with the tone-stage wet branch, after the
dedicated Correction stage. The saved 0-100 value keeps the same meaning as in
the first commit, but the signal it mixes changed when the Correction stage was
split out (`5742325`):

| Topology | Dry branch | Wet branch | Output |
|---|---|---|---|
| 1 (first commit to `5742325^`) | uncorrected input x preamp | whole merged chain (correction + tone) | dry x (1 - w) + wet x w |
| 2 (`5742325` onward, current) | corrected signal x preamp | tone stage applied to the corrected signal | dry x (1 - w) + wet x w |

So at `drywet` below 100 %, topology 1 blended uncorrected and corrected audio,
while topology 2 always applies the correction and only blends tone. Sessions
saved with topology 1 and `drywet` < 100 therefore sound more corrected now.
At 0 % topology 1 is the uncorrected input and topology 2 is the corrected
signal; at 100 % the two differ only by the pre-split merged-gain approximation.

Every save writes the persisted field `processing-topology` (currently `2`).
Sessions saved before the field existed have no key; nih-plug leaves the field
at its default, so they load as topology 2. Topology 1 cannot be recovered from
saved state: the `profile-settings` and `correction-json` keys and the nih-plug
state `version` (which is `P::VERSION`, `0.1.0` in every build) are the same
before and after the split. No migration is attempted, so pre-split sessions
with partial dry/wet keep rendering as topology 2.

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
is rejected off the audio thread; the plugin keeps the last good correction
rather than publishing a partially valid bank. v1 ships **no built-in headphone
profiles** (import-only).

The profile selection (`storedCorrection`, `followActiveDesktop`, or `fixed`
plus an optional profile id) is persisted as a second, size-capped JSON document
(`#[persist = "profile-settings"]`, 4 KiB limit). The profile picker's
**Load file…** entry opens the system file dialog; the background worker
reads and validates a JSON correction file (1 MB read cap, the stored-correction
parser's own limit and validation still apply), then stores the document in
`correction-json`, the basename in `correction-file` and switches to
`storedCorrection`. An invalid file keeps the last good correction and shows
the parser error, with line and column, in the editor's red notice. `storedCorrection` is the
default, so sessions created before profile loading keep their exact correction.
A stored document is published as one legacy tone bank with a bit-exact
Correction switch; profile modes split the correction into the dedicated
`nf-correction` stage.
An invalid or oversized selection falls back to the default instead of failing
state load.

## Desktop profile loading

The plugin can follow the desktop app's active profile. A background worker
thread resolves the profile store, reads and validates one `nf-profile`
document, splits it into a dedicated `nf-correction` bank and the plugin's
target/tone bank, compiles both for the host sample rate, and publishes them
together as a [`BankSet`](src/processor.rs) through the existing triple buffer.
`process()` never reads a file, allocates, or locks; see the realtime contract
below.

**Store location.** The desktop app writes `<app data>/profiles/<id>.json` and
`active.json` (see `rust/apps/desktop/src/profile_store.rs`). For the identifier
`com.neutrafi.eq` in `rust/apps/desktop/tauri.conf.json` that is:

| Platform | Directory |
|---|---|
| macOS | `~/Library/Application Support/com.neutrafi.eq/profiles/` |
| Windows | `%APPDATA%\com.neutrafi.eq\profiles\` |
| Linux | `$XDG_DATA_HOME/com.neutrafi.eq/profiles/` (or `~/.local/share/...`; a relative `XDG_DATA_HOME` is ignored) |

Set `NEUTRAFI_PROFILE_DIR` to override the directory for tests or local
development. In follow/fixed mode the worker re-reads the pointer and profile
every 300 ms (the editor spec's refresh budget) and publishes a new bank only
when the composed correction actually changed, so polling never resets filter
state or clicks. `storedCorrection` mode never polls; it refreshes on
`initialize()` and state loads.

**Conversion.** `src/profile.rs` splits the profile into the dedicated
correction stage and the plugin's tone stage:

| Profile input | Plugin conversion |
|---|---|
| Room correction | `RoomRef.bands` (including per-channel bands) and `preampDb` become an `nf-correction` bank, identical to the desktop stage |
| Headphone correction, parametric | Bands copied directly to `nf-correction` parametric bands, including per-channel bands |
| Headphone correction, graphic/response | Sampled at the ten `nf-eq` graphic centres (31 Hz…16 kHz); outside the imported range the response stays 0 dB, matching `nf-profile`'s no-extrapolation rule |
| `tone.target` | `nf-target` response sampled at the same ten graphic centres (approximate 10-band fit) into the tone bank |
| `tone.userEq` | Graphic bands summed; parametric bands appended within the tone bank's 16-band budget |
| `safety.headroomDb` | Subtracted from the tone bank preamp (attenuation only) |
| `headphone.preampDb` / `room.preampDb` | Carried by the correction stage; its automatic headroom uses whichever attenuation is larger |
| `userEq.preampDb` | Added to the tone bank preamp, then clamped to `nf-eq`'s −24…+24 dB range |

If the target fit and user EQ together exceed 16 tone bands, the remaining
user-EQ bands are dropped and the status carries a note rather than failing the
whole profile.

**Failure behaviour.** A missing `active.json`, an unreadable or invalid
profile, an id/path mismatch, or an oversized document leaves the last good
bank published. The status records the error and the last good profile name; the
plugin never silently switches to flat (except when there is no previous good
configuration at all).

**Sample-rate mismatch.** A profile records the sample rate it was designed
for. The plugin recomputes all coefficients at the host rate and still applies
it, but sets `sample_rate_mismatch` in the status so the editor can show the
product copy ("built at 96 kHz, host is 48 kHz. Re-design it in Neutrafi.").
It does not reject the profile; rejecting would make a 48 kHz desktop profile
unusable in a 44.1 kHz session.

**Double correction.** The product decision is to warn and offer **Disable
systemwide**, never to bypass the plugin silently.
The desktop app reports systemwide status through its local endpoint;
`active.json` itself stores only the active profile id and never a
`systemwide` flag. The plugin still parses an optional `systemwide` (or
`systemwideActive`) boolean from older or hand-written pointers and sets
`ProfileStatus::systemwide_correction` when it is true. CLAP exposes no host
output-device identity, so the plugin cannot prove that systemwide correction
targets the *same* output: the heuristic is deliberately conservative and may
warn when systemwide is active on another device. It is documented at the top
of `src/profile.rs`. `outputDeviceUid` is parsed and exposed in the
status/editor snapshot, but is not matched yet.

**Host-visible text.** nih-plug has no arbitrary read-only text parameter, so
the profile name, state, warnings and error detail are exposed through
`MonitorCorrection::profile_status()` and the editor snapshot, not as a host
parameter. The worker publishes them when they change.

## Realtime contract

`process()` is allocation-free, lock-free, log-free and I/O-free:

- Both stages are compiled off the audio thread by a background profile worker
  into a fixed-size, `Copy` [`BankSet`](src/processor.rs): an `nf-correction`
  bank (16 per-channel stages max) plus the tone bank (26 stages max: 10
  graphic + 16 parametric). The audio thread receives the set through the SPSC
  triple buffer from `nf-correction`; adopting a publication is two atomic
  operations plus a fixed-size copy.
- The worker owns the triple buffer's producer. The control thread only sends
  it a request (sample rate, selection, stored correction JSON); profile file
  I/O and JSON parsing never run on the audio or host thread.
- Filter state lives in fixed arrays inside both stages. `reset()` and bank
  adoption zero them in place; nothing is allocated.
- Inputs are sanitised before the recursive filters, so a NaN/infinity cannot
  poison filter state. State and outputs are flushed to zero below
  `f32::MIN_POSITIVE`, and any non-finite intermediate resets that stage's
  state.
- Parameters are read once per block as atomics. Legacy stored-correction
  bypass is still a bit-exact early-out that touches no samples; profile
  bypass runs the correction stage's preamp-only path. The target controls are
  compared against the last block's values and only set an atomic reload flag
  when they change; the worker does the file I/O, parsing and coefficient
  maths off the audio thread.
- The meter is two `AtomicU32` stores and one `AtomicBool` per block; the
  editor decays and paints it. No `Arc` clone, allocation or lock runs in
  `process()`.
- `LatencyMode::latency_samples()` always returns 24; `initialize()` calls
  `context.set_latency_samples(24)`.

The shared `nf-correction` triple buffer keeps the fresh flag in the same
atomic word as the back index. A separate flag has a real
publish-between-check-and-swap race that can recycle an older slot; that
crate's unit test `every_slot_handoff_is_observed_under_contention` exercises
the fixed version.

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
| `cargo test -p nf-plugin` | 77 passed, 1 ignored (headless PNG render) (correction/tone split and pre-split compatibility, processing core, JSON state + size guard, params and persisted appearance, profile loading/composition, room profiles, target override, response graph, theme contrast, headless editor layout) |
| `cargo test -p nf-eq -p nf-apo` | existing suites pass |
| `cargo clippy -p nf-plugin --all-targets -- -D warnings` | clean (also fixed the pre-existing `nf-eq` `clippy::manual_is_multiple_of` lint under Rust 1.98) |
| `clap-validator validate "target/bundled/Neutrafi Monitor Correction.clap"` | **34 passed, 0 failed, 0 warnings, 10 skipped** (was 30 / 4 / 10 before the vendored nih-plug patches) |
| `pluginval --validate ".../Neutrafi Monitor Correction.vst3" --strictness-level 5 --skip-gui-tests` | SUCCESS |
| `auval -v aufx mcor OpVo` | AU VALIDATION SUCCEEDED after the deep ad-hoc signature; manufacturer `OpVo`, subtype `mcor`, type `aufx` |

The four previously failing `clap-validator` tests now pass:

- `state-reproducibility-basic`, `-binary` and `-buffered` pass because the
  patched `ext_state_load` posts `Task::RescanParamValues` after a successful
  state load.
- `state-invalid-random` passes because the patched `ext_state_load` rejects a
  length prefix above 64 MiB and reads the payload in bounded chunks instead of
  trusting it for `Vec::with_capacity()`.

### State load safety

The fixes live in the vendored nih-plug copy under
`rust/third_party/nih-plug/` (upstream ISC, pinned to
`de421011f41a6d10fc8c7a6084e4f4dee0143683`), wired through the `[patch]` section
in `rust/Cargo.toml`:

1. `Wrapper::ext_state_load` validates the 8-byte length prefix against
   `MAX_STATE_BYTES` (64 MiB) and reads the payload in 64 KiB chunks. CLAP
   streams have no size query, so the chunked read also prevents a corrupt but
   in-range prefix from allocating the full buffer before any bytes arrive.
2. After a successful `set_state_inner`, it schedules
   `Task::RescanParamValues` so hosts invalidate their cached parameter values.

The exact diff, provenance, omitted upstream crates (~1.1 MiB vendored of a
6.7 MiB checkout) and the update procedure are in
[`rust/third_party/nih-plug/PATCHES.md`](../../third_party/nih-plug/PATCHES.md).
This crate also keeps its own defense-in-depth caps: `correction.rs` rejects correction JSON
above 64 KiB and `profile.rs` rejects profile selection JSON above 4 KiB and
profile documents above 1 MiB before parsing.

The 10 skipped tests are for MIDI/note/GUI features this effect does not
implement.

## Known limitations

- The **Disable systemwide** action is live only when the desktop app has its
  local control endpoint open. Without the endpoint the editor keeps the
  instruction-only copy; the plugin correctly warns and never silently
  bypasses. The endpoint is a Unix domain socket on macOS and Linux and a
  named pipe on Windows (`src/ipc_windows.rs`;
  `rust/apps/desktop/src/plugin_ipc.rs`).
- The target picker resyncs from the `target` host parameter every frame, so
  host automation is reflected while the editor is open.
- The profile worker polls `active.json` and the selected profile every 300 ms
  in follow/fixed mode. It publishes only when the composed correction changed.
  Editor changes are queued immediately and also rebuild from the current
  parameters.
- Profile sample-rate mismatches are reported, but the profile is still applied
  with recomputed coefficients rather than rejected.
- Room and headphone corrections both use the desktop's dedicated
  `nf-correction` stage, including per-channel bands.
- Graphic/response headphone corrections and the preference target are fitted
  to the ten-band graphic EQ, so the plugin's response is an approximation at
  the band centres; parametric headphone corrections are exact `nf-eq` bands.
  A graphic profile whose correction and target both act on the same graphic
  centre can differ from the pre-split merged form by up to ~0.2 dB away from
  the centre because the two stages cascade instead of summing gains.
- `Balanced` and `LinearPhase` are reserved enum values and currently use the
  same engine. Latency is always the correction stage's 24-sample delay.
- The correction is an IIR bank (`nf-eq` vocabulary), not a convolution engine.
- No built-in correction/headphone profiles; v1 is import-only.
- Wrappers are macOS-only in this build; no universal binary, notarisation or
  installer. The CLAP itself is portable.
- AAX and JUCE are intentionally absent; nih-plug's `vst3-sys` exporter is
  intentionally not built.
- AU/VST3 wrappers need a deep ad-hoc (or Developer ID) signature on current
  macOS.

## Licensing

The plugin is **AGPL-3.0-only**, like the rest of Neutrafi. Third-party
licences and notice texts are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md):

- nih-plug and `nih_plug_egui` — ISC, from the same pinned revision; `nih_plug`
  is **vendored and locally patched** at `rust/third_party/nih-plug` (see
  `PATCHES.md`); the ISC notice is included in `THIRD_PARTY_NOTICES.md`
- egui / epaint — MIT OR Apache-2.0; egui-baseview, baseview — MIT / MIT OR
  Apache-2.0; GL and windowing transitives are pinned in `rust/Cargo.lock`
- CLAP, clap-wrapper, VST3 SDK ≥ 3.8.0, `{fmt}`, `clap-sys`, rfd - MIT
- AudioUnitSDK — Apache-2.0
- Inter and JetBrains Mono - OFL-1.1; the bundled `assets/fonts/*-OFL.txt`
  texts sit beside the font files
- `vst3-sys` (GPL-3.0) — **not linked**

**VST is a trademark of Steinberg Media Technologies GmbH.** No VST logo is
used and "VST3" appears only as a descriptive format name.
