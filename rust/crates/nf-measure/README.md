# nf-measure

Platform-neutral room-measurement core for Neutrafi. It has no Core Audio code,
builds on every OS and runs its tests without hardware. A platform backend
supplies the device I/O through [`Platform`](#platform-hooks). The macOS backend
is in `nf-audio-macos`, the Linux backend in `nf-audio-linux` and the Windows
backend (WASAPI) in `nf-audio-windows`.

## What is here

- `session.rs`: `MeasurementSession` runs one capture. It validates a
  `MeasureConfig`, suspends the live playback tap through a `LiveTapHook`, plays
  the precomputed sweep timeline on one output channel, records the selected
  input (plus an optional loopback reference) and restores the tap on every exit
  path, including cancel, error and a dropped session.
- `worker.rs`: the capture worker. After capture it deconvolves with `nf-room`,
  extracts the impulse response and analyses it.
- `capture.rs`, `ring.rs`: `CaptureSink`, the only object the platform callback
  touches. It pushes interleaved samples into a preallocated lock-free ring and
  updates atomic peak and RMS counters.
- `drift.rs`: clock drift from the loopback reference.
- `diagnostics.rs`: level, noise floor, clipping, direct-sound and processed
  microphone checks.
- `level.rs`: the 2 s pink-noise level check.
- `live_input.rs`: a live input stream for tracking.
- `playback.rs`, `playback/click_train.rs`: sweep, noise burst and click-train
  timelines, and the playback backend contract.
- `render.rs`: output routing and the pure buffer renderers. The C entry points
  the Objective-C shim calls are in `nf-audio-macos`.
- `results.rs`, `types.rs`, `config.rs`: result, error and configuration types.
- `fake.rs`: test backends, compiled for tests only.

## Platforms

| Platform | Backend | Status |
| --- | --- | --- |
| macOS 14.2+ | `nf-audio-macos::PLATFORM` (Core Audio) | Shipping in the desktop. |
| Linux | `nf-audio-linux::measurement::PLATFORM` (PipeWire) | In the desktop. Tested on a private PipeWire; not verified on hardware. |
| Other | none | Every query answers `Unsupported`, and `permission_status` answers `Unknown`. |

## Platform hooks

`platform.rs` defines `Platform`: a measurement backend factory, a playback
backend factory, input device listing, the default output UID, output channel
count, and microphone permission status and request. A backend crate exports
one `Platform` value. The desktop passes it to `install_platform` once at
startup, before anything can measure. The first call takes effect; later calls
are ignored.

With nothing installed, every query gives the answer a platform without a
backend gives: `Unsupported` errors for devices, capture and playback, and
`PermissionStatus::Unknown` for permission. `tests/platform_install.rs` checks
both states.

## Platforms

- macOS 14.2 and later: Core Audio, in `nf-audio-macos`. Device listing,
  measurement, sweep and click-train playback, and microphone TCC.
- Windows: WASAPI, in `nf-audio-windows` (`measurement`). Device listing,
  measurement, sweep and noise playback, and click-train playback. Measurements
  are aligned to the render clock to within a frame plus clock-read jitter; the
  device-internal latency is not corrected. The microphone status comes from the
  privacy switches. The WASAPI code has been compiled for Windows but not yet
  run on Windows hardware.
- Other systems: no backend, so each query gives its Unsupported error.

## Realtime rules

The platform callback is the only realtime thread on the capture path. It may
write the preallocated `CaptureSink`, copy the timeline and update atomics. It
must not allocate, lock, log or call code that can panic. The ring is single
producer and single consumer; the worker drains it after capture stops.

## Clock drift

When input and output are different devices, the backend may compensate drift.
If a loopback channel is configured, the same sweep is captured electrically
too, and the first and last reference arrivals give a signed ppm estimate.
Without a loopback and with different devices, the result carries
`measure.no_drift_reference`, so the UI treats phase and impulse-response
results as magnitude-only.

## Limits

- R1 measures one seat at a time, stereo, at the requested rate (48 kHz by
  default).
- One capture is at most `MAX_CAPTURE_SECONDS` (120 s).
- The loopback reference must be an input channel of the selected input device.
- A quiet pre-roll and a strong direct sound are needed for trustworthy phase
  and SNR. The result reports `measure.too_quiet`, `measure.noisy_room`,
  `measure.clipped` and drift warnings instead of accepting them silently.
- An input the system may process, by removing noise for instance, gives
  `measure.processed_input`. Only the Windows backend can tell.

## Build and test

```sh
cd rust
CARGO_HOME=/tmp/nf-cargo cargo test -p nf-measure
```

No hardware is needed. The Core Audio backend tests, and the hardware checks
that need a microphone or a loopback device, are in `nf-audio-macos`.
The PipeWire backend tests run on a private PipeWire and are in
`nf-audio-linux`.
