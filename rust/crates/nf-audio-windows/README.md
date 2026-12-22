# nf-audio-windows

The Windows side of Neutrafi's audio: the audio processing object (APO) effect
setup, and the WASAPI backend for room measurement.

## Effect setup

`src/effect` and `src/native` install, remove and report Neutrafi's unsigned COM
effect. For each render output it backs up the FxProperties values, writes the
composite effect lists that point at Neutrafi, and restores the backup on
removal. Only an audio enhancements switch that was there before setup keeps the
value it has then, because it is the user's and setup never writes it. The setup
runs as an administrator and restarts the audio services.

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
- Effects: both streams are raw where the device offers it
  (`System.Devices.AudioDevice.RawProcessingSupported`), so the maker's and
  Windows' stream and mode effects, such as noise suppression, gain control or
  loudness, do not change the sweep. An endpoint effect still runs on a raw
  stream; Neutrafi's own passes sound through while a measurement runs. When a
  microphone has no raw stream and its audio enhancements are on, the result
  carries `measure.processed_input`.
- Click trains: the render thread loops the train until cancel, and a cancel
  returns Ok, as on macOS and Linux. A second timeline plays on its own output
  channel and needs a looping plan. Bad channels and lengths give the same
  InvalidConfig errors as the other platforms.
- Start alignment: the render and capture threads start separately, so the
  offset between them changes from session to session by milliseconds. The
  render thread reads the QPC time of its first callback from
  `IAudioClock::GetPosition`; the capture thread reads the QPC time of its first
  packet from `GetBuffer`. Both times are 100 ns units, so no QPC frequency is
  read. `align.rs` turns the difference into whole frames at the plan's rate,
  rounded to the nearest frame: capture that began later gets that many zero
  frames in front, and capture that began earlier loses that many frames. The
  arithmetic is pure and tested on every platform.
- Expected precision: one frame at the plan rate (about 21 µs at 48 kHz) plus
  the jitter of the two QPC reads. Windows does not report the latency inside
  the device (DAC output, ADC input, USB or Bluetooth buffering).
  `GetStreamLatency` reports only the engine's share. So the recording lines up
  with the engine's timeline, not with the sound in the room: a fixed offset per
  device pair remains. Not measured on Windows hardware yet.
- Clocks: different input and output endpoints run on separate clocks with no
  shared resampler, so the drift warning rules are the same as on macOS.

Tests: `tests/measure_pure.rs` runs everywhere. `tests/measure_hardware.rs` runs
only on Windows and needs a render and a capture endpoint; it skips with a
printed reason when there is none, or fails when `NF_WASAPI_TESTS=require` is
set. The measurement checks play a sweep through the default speakers.
