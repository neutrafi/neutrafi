# nf-audio-macos

Minimal live macOS system-audio adapter for the global EQ.

- `src/live.m` is a small Objective-C/Core Audio shim: it creates a private
  system tap, a private aggregate, and one `AudioDeviceIOProc`, then calls a
  Rust `StereoProcessor` with interleaved stereo scratch buffers.
- `src/lib.rs` owns the Rust side, error mapping, and a `MacAudioSession`.
- `examples/probe.rs` starts a pass-through session for 2 seconds.
- `examples/live_eq.rs` applies a +6 dB peaking band and prints callback/peak
  counters.

**Status:** compiles and the start/stop path has been exercised, but live
callback verification is gated by macOS **System Audio Recording** permission
and by Core Audio's tap start behaviour when the system is idle. The first
session can wait for the first tapped frame; start it while audio is playing
and grant the permission prompt. This shim is intentionally transitional; the
migration plan moves the adapter to `objc2-core-audio` once the DSP/UI slice is
stable.

Build:

```sh
cd rust
CARGO_HOME=/tmp/nf-cargo cargo check -p nf-audio-macos
CARGO_HOME=/tmp/nf-cargo cargo run -p nf-audio-macos --example probe
```
