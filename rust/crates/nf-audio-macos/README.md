# nf-audio-macos

macOS Core Audio adapters for Neutrafi:

- **Live playback tap** (`src/live.m`, `src/lib.rs`) applies the global EQ to
  system playback through a private process tap and aggregate device.
- **Room measurement backend** (`src/measurement.m`, `src/measurement_*.m`,
  `src/measurement/`) supplies the Core Audio half of `nf-measure`: device
  listing, microphone permission, the duplex capture aggregate, sweep and click
  playback, and the realtime render entry points. The platform-neutral core
  (sessions, capture ring, drift, analysis hand-off) is in
  [`nf-measure`](../nf-measure/README.md).

The two are mutually exclusive at the device level. Measurement never stops the
live tap by itself: the desktop passes a `LiveTapHook` that suspends live audio
before the measurement device is created and restores it on success, cancel,
error or drop.

A check of the saved Correction is the exception. The tap leaves out Neutrafi's
own sound, so live audio stays on and plays the sweep itself in place of its
input (`src/check_sweep.rs`), and the measurement only records.

## Measurement backend

`PLATFORM` is this crate's `nf_measure::Platform` value. The desktop installs
it once at startup on macOS (`nf_measure::install_platform(&nf_audio_macos::PLATFORM)`,
in the Tauri setup). Until then every measurement call answers as a platform
without a backend does.

```
nf-measure (platform-neutral)
  └─ MeasurementSession, PlaybackBackend, Platform hooks
        ▲ implemented here
nf-audio-macos
  ├─ macos.rs                      device list, default output, channels, TCC,
  │                                MacMeasurementBackend
  ├─ measurement/playback/mac.rs   MacPlaybackBackend (timeline on Core Audio)
  ├─ measurement*.m                Objective-C shims (aggregate, playback)
  ├─ measurement/render.rs         C entry points nf_measure_render_output and
  │                                nf_measure_render_loop, called by the shims
  └─ measurement/hardware_tests.rs hardware checks, ignored by default
```

The IOProc is the only realtime thread on the capture path. It zeroes output
buffers, writes the precomputed mono timeline to one channel, gathers the
selected input channel(s) into a preallocated block, then calls
`CaptureSink::push_interleaved` in `nf-measure`. Those rules, and the render
entry points' `AudioCallbackGuard` and panic handling, are in the nf-measure
README and `REALTIME_AUDIO.md`.

### Core Audio aggregate

When input and output are different Core Audio devices, the aggregate enables
subdevice drift compensation (`kAudioSubDeviceDriftCompensationKey`, high
quality). The aggregate is private and temporary, and it is destroyed on every
exit path.

### TCC permissions

macOS 14.2+ requires **Microphone** access for the input device, in addition to
**System Audio Recording** for the live playback tap. The commands expose the
`AVCaptureDevice` authorization status and request path. The app bundle must
include `NSMicrophoneUsageDescription` in `Info.plist`; without it macOS denies
the request (and a bundled app may terminate). Grant or deny is per bundle ID
and can be revoked in System Settings → Privacy & Security → Microphone.

### Limitations

- macOS 14.2+ only.
- A capture or click track whose device goes away reports an error a few seconds
  later; Core Audio sends no event the shims listen to.
- The live tap is stopped rather than paused, so restoration rebuilds the
  aggregate (~100 ms of silence) after a measurement.
- `measurement.m` is intentionally a small C/ObjC shim; the plan is to move it
  to `objc2-core-audio` once the DSP/UI slice is stable.

## Build and test

```sh
cd rust
cargo test -p nf-measure        # core, any OS
cargo test -p nf-audio-macos    # macOS only
cargo test -p neutrafi-desktop
cargo clippy -p nf-audio-macos --all-targets --no-deps -- -D warnings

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
`StereoProcessor` with interleaved stereo scratch buffers. A session keeps the
default output and sample rate it started with. `output_changed` says when
either is no longer in use, and the desktop then starts a new session. Live
callback verification is gated by macOS **System Audio Recording** permission.
This shim is intentionally transitional; it stays separate from the measurement
backend.
