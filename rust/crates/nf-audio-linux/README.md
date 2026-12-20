# nf-audio-linux

The Linux live correction engine. It runs a `StereoProcessor` between a
PipeWire sink that applications play into and the real output device. The
crate compiles only on Linux (`#![cfg(target_os = "linux")]`); macOS and
Windows builds never load libpipewire.

Status: the engine, the takeover and restore contract, the sink volume, the
application moves, the restart recovery and the tests are in place. The
processing test checks the corrected signal on a private PipeWire. Not measured
on real hardware yet. The desktop app does not use this crate yet; wiring it in
is a separate change.

## Signal path

```text
app ──► neutrafi (Audio/Sink, capture stream, Input)
            │  capture callback triggers the playback stream
            ▼
        neutrafi-output (output stream, TRIGGER)
            │  target.object = the real device
            ▼
        real output device (for example fake-speakers in tests)
```

- **Capture stream** `neutrafi`, `Direction::Input`. Declared as an
  `Audio/Sink` so applications and the default-sink setting can select it.
  Its process callback only calls `trigger_process()` on the playback
  stream; with no playback connected it drops its buffer so the graph never
  stalls.
- **Playback stream** `neutrafi-output`, `Direction::Output`, with
  `StreamFlags::TRIGGER`, so PipeWire schedules it only when the capture
  side triggers it (the same arrangement as PipeWire's `module-loopback`).
  It takes the newest capture block, drops older ones, runs the processor
  and writes one playback block. Missing input is zero-filled.
- Both streams ask for F32LE interleaved stereo at one rate, fixed when the
  session starts. PipeWire resamples if the graph runs at another rate, so
  the processor only sees the prepared rate.
- The playback stream never targets `neutrafi` itself. `check_target`
  refuses that name with `NoOutput`, which removes the feedback loop.

## Threading

- PipeWire objects are not `Send`. One thread named `neutrafi-pipewire` owns
  the main loop, context, core, registry, the `default` metadata and both
  streams (`src/engine.rs`).
- `LinuxAudioSession` talks to that thread through a `pipewire::channel`
  (for `Stop`) and shared atomics (`src/rt.rs` `Shared`: fault flag, buffer
  size, the two stream pointers).
- `start` waits up to 5 s for both streams to reach `Paused` or `Streaming`.
  On timeout it sends `Stop`, returns `Unavailable` and does not join the
  thread (the thread exits on its own once it sees `Stop`).
- `Drop` (and `stop`) sends `Stop` and joins the thread.

## Realtime rules

The process callbacks run on PipeWire's data thread. They follow
`REALTIME_AUDIO.md`:

- No allocation, lock, log, print, file or network access, or blocking in
  `capture_process` and `playback_process`. `Render::render` works on
  preallocated scratch for `MAX_FRAMES` (8192) and processes longer blocks
  in chunks.
- `StereoProcessor::process` runs inside `catch_unwind`. After a panic the
  engine sets `faulted`, passes the input through unchanged and never calls
  the processor again.
- Each callback is wrapped in `CallbackGuard`, which sets a thread-local
  flag that `in_audio_callback()` reports.
- Raw stream pointers shared between the callbacks are `AtomicPtr`s. They
  are dereferenced only through `stream_ref`, and each `unsafe` block states
  why the pointer is valid (`src/rt.rs`, `src/streams.rs`).
- The copy, chunk and zero-fill logic is a pure function over slices in
  `rt.rs`, so its tests need no PipeWire. A counting allocator test checks
  that a normal block does not allocate.

## Takeover and restore contract

`LinuxAudioSession::start(processor, SessionOptions { restore_file })`:

1. Waits for the `default` metadata (the session manager publishes it after
   startup).
2. Reads `default.configured.audio.sink` and `default.audio.sink`.
   `previous` is the configured value, or the restore file's value when the
   configured value is already `neutrafi` (a crash left it). A previous value
   that names `neutrafi` is dropped.
3. Picks the target (`graph::choose_target`): `previous`, then the effective
   default, then the highest `priority.session` real `Audio/Sink`, ties to the
   lowest node id. None means `NoOutput`.
4. Writes the restore file (`{"previous":"<name>"}`, or `{"previous":"unset"}`
   when no default was set) by writing a temp file and renaming it. This happens **before** the
   default is changed.
5. Connects both streams, then sets `default.configured.audio.sink` to
   `{"name":"neutrafi"}`. The setting is written after the streams are up,
   because WirePlumber drops a configured name that does not exist yet.

While running:

- A change of `default.configured.audio.sink` to another real sink (the user
  picked an output) moves the playback stream there. The new sink is saved as
  `previous` in the restore file, and the default is set back to `neutrafi`.
  Setting it to `neutrafi` itself is ignored,
  since Neutrafi is never a real sink.
- When the target sink is removed, the playback stream moves to the
  highest-priority remaining real sink. With none left it keeps running silent
  and reports an empty target.

`stop` and `Drop`:

- Disconnect the playback stream, restore `previous` (clearing the key when it
  was unset), delete the restore file, and quit the loop.

`restore_after_crash(path)`:

- If the restore file exists and no `neutrafi` node exists, restores the saved
  default, deletes the file and returns `Ok(true)`. Otherwise `Ok(false)`.

`probe()` reports the target and rate without changing anything. `available()`
says whether a PipeWire server answers.

## Sink volume

The `neutrafi` sink shows the system volume, the way macOS does. The engine
never applies it to the audio, so the level moves only on the device.

- At start the device's channel volumes and mute are copied onto the sink
  (`initial_volume` is the fallback when the device's Props cannot be read).
  The copy waits until the capture stream streams: PipeWire ignores a Props
  write made before that, and the device value would be lost.
- The sink's software volume (`softVolumes`, `softMute`) stays at unity, the
  same arrangement as PipeWire's filter-chain `capture.volumes`. Mute on the
  sink is silence through the engine.
- A change the user makes on the sink (`pactl set-sink-volume neutrafi`, or
  the sink's own volume control) is reported to `SessionOptions::on_sink_volume`
  once, and the caller applies it to the device. The engine sets the sink's
  software volume back to unity first, so the level never reaches the audio
  twice. The device is never set to 100 % by the engine.
- `LinuxAudioSession::set_sink_volume` shows a new value on the sink without
  calling back, for the caller's own changes.
- The loop guard is `volume::Level`. It writes only a value that differs by
  more than 1e-4 from what the sink holds, and it reports only a change the
  sink made itself. A report before the sink is known is ignored.

## Application streams

While the session runs, playback streams that PipeWire connects to a real sink
are moved to `neutrafi`, including streams pinned to a device. This uses the
same `default` metadata key as `pipewire-pulse`: `target.object` holds the
sink's object serial with type `Spa:Id` on the stream's node id (`src/graph.rs`
`KEY_TARGET_OBJECT`, `src/engine/apps.rs`). On stop each stream gets back its
previous value (or is unpinned when it had none). A stream that goes away
is forgotten, so its move is not written again.

- Streams whose negotiated format is encoded (IEC958 or DSD) stay on their
  device and are not corrected. The classifier is `format::kind_of`. Float PCM
  ports are negotiated as subtype `dsp`, not `raw`, so `dsp` counts as PCM.
- Unlinked streams advertise the adapter's generic PCM format list, so only the
  negotiated `Format` param is used for the decision.
- `LiveInfo::moved_streams` and `passthrough_streams` count the two groups.
- Passthrough is not tested end to end. A null sink refuses IEC958
  ("no target node available"), so the classifier and the move decision are
  unit tested only. Verify on an IEC958 device before relying on it.

## WirePlumber restart

The engine survives a WirePlumber restart, which publishes a new `default`
metadata object.

- `Conn` reports `DefaultsGone` when the metadata global is removed (the
  engine clears its defaults and moves) and `DefaultsBack` when a metadata
  global is bound again.
- On `DefaultsBack` the engine syncs, waits for the values, then reclaims:
  it writes `default.configured.audio.sink` to `neutrafi` if it is not, writes
  the moves again with the same values, and reconciles the streams. The restore
  file keeps the output the user had before the takeover.

## Running the tests

```sh
cd rust
cargo test -p nf-audio-linux
```

Unit tests need no PipeWire. Integration tests (`tests/engine.rs`,
`tests/volume.rs`, `tests/apps.rs`, `tests/recovery.rs`) start a **private**
PipeWire and WirePlumber for each test:

- A new temp folder holds the runtime, state and config directories. The
  harness sets `XDG_RUNTIME_DIR`, `PIPEWIRE_RUNTIME_DIR`, `XDG_STATE_HOME` and
  `XDG_CONFIG_HOME` inside it, and removes `PIPEWIRE_REMOTE`, `PULSE_SERVER`
  and `DBUS_SESSION_BUS_ADDRESS` before it starts the children.
- The daemon config defines `fake-speakers` (priority 1000) and
  `fake-headphones` (priority 900) as null sinks. WirePlumber runs with its
  hardware monitors off.
- Children are killed on drop, also when a test panics. The real desktop
  server is never contacted.
- If `pipewire` or `wireplumber` is missing, each test prints why and passes.
  Set `NF_PIPEWIRE_TESTS=require` to make that a failure (CI does this).
- Tests share a process-wide lock, so they run one at a time.
- `tests/recovery.rs` kills the private WirePlumber and starts a new one
  (`Pipe::restart_wireplumber`) while the session is live.

WirePlumber 0.4 (Ubuntu 24.04, `wireplumber` 0.4.17 with PipeWire 1.0.5):
the harness starts a private session D-Bus (WirePlumber 0.4 exits without
one) and writes the monitor switches as Lua. Measured in a local
`ubuntu:24.04` container: the volume tests pass; the application move,
default-change and restart tests fail. Not diagnosed yet, so 0.4 is not
supported by the engine.

Coverage: `cargo llvm-cov -p nf-audio-linux --summary-only` (line 88.39 %
with PipeWire installed). The workspace figure needs `rust/ui/dist`.

## Scheduling

Both streams carry the same `node.group` and `node.link-group`
(`neutrafi-<pid>`), as PipeWire's module-loopback does. The group puts the
sink side under the output device's driver, so the capture callback runs in
the same cycle; the link group stops the session manager from linking the two
streams to each other. Playback connects first with `TRIGGER`, capture uses
`ASYNC` (PipeWire 0.3.73+) because its buffers are dequeued in the playback
stream's process(). Without the group the capture side had no driver and
never ran.

## Room measurement

`measurement` is the Linux backend of `nf-measure`. It exports
`measurement::PLATFORM`, which the desktop installs with
`nf_measure::install_platform` once at startup. The desktop does not install it
yet; that is a separate change.

- **Inputs.** Every PipeWire `Audio/Source` node, except monitors and Neutrafi's
  own nodes. `uid` is `node.name`, `name` is `node.description`. Channels come
  from `audio.channels`, or from the count in `audio.position` when a node
  (a null sink, for example) reports only positions. The rate is `audio.rate`,
  else the graph clock, else 0. `available_sample_rates` is empty: the rates a
  node offers are not read. Transport: a `device.bus` of `usb`, `bluetooth` or
  `pci` maps to USB, Bluetooth or built-in; a `device.api` of `bluez5` is
  Bluetooth; a `node.virtual` node is virtual; anything else is unknown.
- **Default output.** The default sink's `node.name`. While the default is
  Neutrafi's own sink, the device the live engine plays to. The engine
  publishes that target in `publish`, and it is cleared when the engine stops.
  With no live target, the call fails with a message.
- **Permission.** Always `Authorized`. A normal app needs no microphone prompt
  on Linux. Under Flatpak, access goes through the device portal. This crate
  does not run that flow and does not detect a refusal, so a refused source may
  simply be missing from the list. Not tested under Flatpak.
- **Capture and playback.** One PipeWire thread per measurement. It holds a
  playback stream on the output and a capture stream on the input, both at the
  plan's rate, in one `node.group`, both `target.object` on the named node with
  `node.dont-reconnect` and `node.dont-fallback`. Both ask for F32 with one
  channel per device channel, without remixing. The playback stream has the
  `TRIGGER` flag: it plays only when the capture callback triggers it. That
  callback triggers playback before it copies a block, and drops the block if
  the trigger fails, so the sweep is never played before recording has begun.
  Callbacks use no allocation, lock, log or panic; the capture callback only
  triggers and copies into the `CaptureSink`.
- **Start, cancel, failure.** Streams must come up within 5 s. A cancel stops the
  streams and joins the thread. A stream error, including a device removed
  during the capture, fails the measurement with the PipeWire message. A capture
  that runs past its length plus 5 s fails with a timeout.
- **Playback clock.** `start_host_time_ns` is the PipeWire monotonic clock
  (`CLOCK_MONOTONIC`, nanoseconds) at the first callback. It is not Mach time.
  The survey ingest locates the sweep by peak picking and does not compare it.
- **Looping.** A looping plan (the click train) repeats its timeline with the
  wrap at its period, and the second timeline goes on its own device channel.
  It plays until cancelled, which returns `Ok`, as on macOS. A second timeline
  on a one-shot plan, or a second channel the device lacks, is `InvalidConfig`.
- **Start alignment.** Each sweep block plays in the graph cycle that records
  its matching block, so the sweep and the recording start together. Both
  streams share one driver through the group. This holds on the private graph;
  it is not measured on hardware, where the two devices have separate clocks.
- **Clock drift.** Input and output on different devices run on different
  clocks. This crate does not correct drift, and it does not measure it on
  hardware. The `measure.no_drift_reference` warning is unchanged. The private
  graph test uses one clock, so it shows delay and level but not drift.

### Tests

`tests/measure_devices.rs` and `tests/measure_session.rs` run on the private
PipeWire of the test harness. `pw-loopback` makes a virtual source
(`fake-mic`) that carries the `fake-speakers` output, so a full
`MeasurementSession` records its own sweep. The session test checks:

- the direct sound arrives 21.33 ms (one 1024-frame quantum) after the pre-roll
  on this graph, within 0 to 200 ms, and five runs agree within 1 ms. Each run
  is a new session with new streams. The analysis finds the direct sound in the
  data, so the impulse response is still right;
- the recorded peak is the played -20 dBFS within 1 dB, and the impulse
  response peak is -20 dB, which is the played level through a unity path;
- cancel, a missing input, a channel the device lacks, a device removed during
  the capture, a missing output and a second channel the device lacks give the
  right errors, a loop runs past its period until cancelled, and no
  `neutrafi-measure*` node is left behind.

These tests show the Linux path works on a private graph. They do not show
latency, level or deadlines on real hardware. Not verified on hardware.
