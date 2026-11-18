# nf-audio-macos

macOS Core Audio adapters for Neutrafi:

- **Live playback tap** (`src/live.m`, `src/lib.rs`) applies the global EQ to
  system playback through a private process tap and aggregate device.
- **Exclusive room measurement** (`src/measurement.m`,
  `src/measurement/`) records an ESS sweep from a chosen output into a chosen
  input, deconvolves it with `nf-room`, and emits an impulse response plus an
  analysis summary.

The two are mutually exclusive at the device level. Measurement never stops the
live tap by itself: the desktop passes a `LiveTapHook` that suspends live audio
before the measurement device is created and restores it on success, cancel,
error or drop.

## Measurement architecture

```
Tauri measure_commands
  └─ MeasurementSession (Rust worker)
       ├─ HookGuard::suspend  → stop live tap
       ├─ Core Audio aggregate (duplex)
       │    output subdevice: requested channel carries the timeline
       │    input subdevice:  microphone channel (+ optional loopback)
       │    high-quality drift compensation when input ≠ output
       ├─ CaptureSink (called by the IOProc)
       │    preallocated SPSC ring + atomic peak/RMS/frame counters
       └─ off-thread: nf-room deconvolution, IR extraction, analyze()
```

`MeasurementSession::start(MeasureConfig, SessionOptions)` validates the
request, expands the `nf-room` ESS into a mono timeline, starts a worker and
streams `SessionEvent`s. The UI-facing flow is:

1. `measure_permission_status` / `measure_request_permission` (microphone TCC).
2. `measure_list_inputs` for UIDs, channels, rates and transport.
3. `measure_level_check` (2 s pink-noise burst → RMS/peak/noise floor/SNR).
4. `measure_start` with output UID/channel, input UID/channel, optional loopback
   channel, rate, sweep and repeats. Progress/level/done/error arrive on
   `measure://*` events.
5. `measure_cancel` at any time. Cancellation restores live audio and emits
   `measure://error` with code `measure.cancelled`.

The result contains the extracted IR (not the raw recording) and an `nf-room`
summary: direct delay, peak, onset, RT60/T20/T30, pre-arrival SNR and a
log-spaced magnitude curve. Raw input and loopback samples stay in-process for
diagnostics and never cross IPC.

### Realtime rules

The IOProc is the only realtime thread. It:

- zeroes output buffers and writes the precomputed mono timeline to one channel;
- gathers the selected input channel(s) into a preallocated scratch block;
- calls a Rust sink that only performs bounded loops, atomics and a memcpy into
  a preallocated SPSC ring.

It does **not** allocate, free, lock, log, print, dispatch, call Objective-C or
Rust code that can panic, or touch files/network. The ring is single-producer /
single-consumer; the worker drains it only after capture stops. Levels and frame
counts are atomics read by the control thread. `cargo test -p nf-audio-macos`
covers the ring, drift estimator, diagnostics and hook restoration without
hardware.

### Clock drift

When input and output are different Core Audio devices, the aggregate enables
subdevice drift compensation (`kAudioSubDeviceDriftCompensationKey`,
high quality). If a loopback channel is configured, the same sweep is captured
electrically and the measurement compares the first and last reference arrival
to report a signed ppm estimate. Without a loopback and with different devices,
the result carries `measure.no_drift_reference` (and a USB-mic advisory) so the
UI can treat phase/IR results as magnitude-only.

### TCC permissions

macOS 14.2+ requires **Microphone** access for the input device, in addition to
**System Audio Recording** for the live playback tap. The commands expose the
`AVCaptureDevice` authorization status and request path. The app bundle must
include `NSMicrophoneUsageDescription` in `Info.plist`; without it macOS denies
the request (and a bundled app may terminate). Grant/deny is per bundle ID and
can be revoked in System Settings → Privacy & Security → Microphone.

### Limitations

- macOS 14.2+ only; no Windows/Linux measurement backend yet.
- R1 measures one seat at a time, stereo, at the requested rate (48 kHz is the
  default). Devices that cannot provide the rate are rejected by the aggregate.
- The loopback reference must be an input channel of the selected input device
  (the usual XLR-interface electrical loopback). A loopback on a third device is
  not part of the aggregate.
- The aggregate is private and temporary; it is destroyed on every exit path.
  The live tap is stopped rather than paused, so restoration rebuilds the
  aggregate (~100 ms of silence) after a measurement.
- `measurement.m` is intentionally a small C/ObjC shim; the plan is to move it
  to `objc2-core-audio` once the DSP/UI slice is stable. No Swift sources are
  touched by measurement.
- A quiet pre-roll and a strong direct sound are required for trustworthy
  phase/SNR. The result reports `measure.too_quiet`, `measure.noisy_room`,
  `measure.clipped` and drift warnings instead of silently accepting them.

## Build and test

```sh
cd rust
CARGO_HOME=/tmp/nf-cargo cargo test -p nf-audio-macos
CARGO_HOME=/tmp/nf-cargo cargo test -p neutrafi-desktop
CARGO_HOME=/tmp/nf-cargo cargo clippy -p nf-audio-macos --all-targets --no-deps -- -D warnings

# Hardware path (needs Microphone TCC and a microphone):
NF_HW_TEST=1 cargo test -p nf-audio-macos hardware_default_devices_capture_an_ir_peak -- --ignored --nocapture

# Virtual electrical loopback if BlackHole 2ch is installed:
NF_HW_TEST=1 cargo test -p nf-audio-macos hardware_virtual_loopback_captures_a_loud_ir -- --ignored --nocapture
```

`examples/probe.rs` and `examples/live_eq.rs` exercise the live tap, not the
measurement session.

## Live tap status

`src/live.m` is a small Objective-C/Core Audio shim: it creates a private system
tap, a private aggregate, and one `AudioDeviceIOProc`, then calls a Rust
`StereoProcessor` with interleaved stereo scratch buffers. Live callback
verification is gated by macOS **System Audio Recording** permission. This shim
is intentionally transitional; it stays separate from the measurement backend.
