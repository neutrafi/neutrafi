# nf-audio-windows

The Windows side of Neutrafi's audio: the audio processing object (APO) effect
setup, and the WASAPI backend for room measurement.

## Effect setup

`src/effect` and `src/native` install, remove and report Neutrafi's unsigned COM
effect. For each render output it backs up the FxProperties values, writes the
composite effect lists that point at Neutrafi, and restores the backup on
removal. The setup runs as an administrator and restarts the audio services.

## Measurement

`src/measurement` implements the [`nf-measure`](../nf-measure) platform hooks
with WASAPI. `measurement::PLATFORM` is the value the desktop passes to
`nf_measure::install_platform` on Windows.

- Devices: `list_input_devices` lists active capture endpoints. Each has its
  endpoint ID as UID, its friendly name, the channels and rate of its mix
  format, and a transport from its enumerator: `USB`, `BTHENUM` and the like,
  `HDAUDIO` as built-in, anything else unknown. `default_output_uid` and
  `output_channel_count` read the render endpoints.
- Microphone permission: desktop apps get no Windows prompt, so
  `permission_status` reads the consent switches under
  `CapabilityAccessManager\ConsentStore\microphone` (machine and user, with
  `NonPackaged`). A Deny in any switch is denied. A microphone that Windows
  refuses at open time is reported as a permission error too.
- Capture and playback: one render thread and one capture thread, each a
  shared-mode, event-driven stream in 32-bit float at the plan's rate. Windows
  converts the rate with its own resampler, so the channel count stays the mix
  format's. The threads register with MMCSS as "Pro Audio" and follow
  `REALTIME_AUDIO.md`: no allocation, lock, log or panic in the loops.
- Not implemented: click trains (the live locating playback). They report an
  unsupported error.
- Clocks: different input and output endpoints run on separate clocks with no
  shared resampler, so the drift warning rules are the same as on macOS.

Tests: `tests/measure_pure.rs` runs everywhere. `tests/measure_hardware.rs` runs
only on Windows and needs a render and a capture endpoint; it skips with a
printed reason when there is none, or fails when `NF_WASAPI_TESTS=require` is
set. The measurement checks play a sweep through the default speakers.
