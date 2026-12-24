# nf-audio-linux

The Linux live correction engine. It runs a `StereoProcessor` between a
PipeWire sink that applications play into and the real output device. The
crate compiles only on Linux (`#![cfg(target_os = "linux")]`); macOS and
Windows builds never load libpipewire.

Status: the engine, the takeover and restore contract, the sink volume, the
application moves, the restart recovery, the crash stream pins and the dropout
counters are in place. The tests run on WirePlumber 0.4.17 with PipeWire 1.0.5
and WirePlumber 0.5.21 with PipeWire 1.6.12. The processing test checks the
corrected signal on a private PipeWire. The desktop app runs it as its Linux
live engine. Not measured on real hardware yet.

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
- Both streams ask for interleaved F32LE at one rate. The sink is stereo. The
  output stream has the channels of the device, because the route in use picks
  the two that play. The rate is fixed when the session starts. PipeWire
  resamples if the graph runs at another rate, so the processor only sees the
  prepared rate. PipeWire resamples each stream on its own then, so a capture
  block can be one frame longer or shorter than the playback block. The odd
  frame waits for the next block.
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
- `Drop` (and `stop`) sends `Stop` and joins the thread. The thread ends after
  5 s when the server does not answer, and the restore file stays for the next
  start.
- `probe` and `restore_after_crash` work on a thread of their own and give up on
  it after 5 s. That thread stays connected until the server answers. PipeWire 1.0
  stops sending metadata changes to every client when a client disconnects while
  its request for the metadata is open.

## Realtime rules

The process callbacks run on PipeWire's data thread. They follow
`REALTIME_AUDIO.md`:

- No allocation, lock, log, print, file or network access, or blocking in
  `capture_process` and `playback_process`. `Render::render` works on
  preallocated scratch for `MAX_FRAMES` (8192) and processes longer blocks
  in chunks.
- `StereoProcessor::process` runs inside `catch_unwind`. After a panic the
  engine sets `faulted`, passes the input through with only the software
  volume and mute (`StereoProcessor::volume`), and never calls `process`
  again.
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
   that names `neutrafi` is dropped. A damaged restore file is logged and
   counts as having no previous value.
3. Picks the target (`graph::choose_target`): `previous`, then the effective
   default, then the highest `priority.session` real `Audio/Sink`, ties to the
   lowest node id. None means `NoOutput`. A sink that is not plugged in is taken
   only when there is no other.
4. Writes the restore file (`{"previous":"<name>","pins":[]}`, or
   `"previous":"unset"` when no default was set) by writing a temp file and
   renaming it. This happens **before** the default is changed.
5. Connects both streams, then sets `default.configured.audio.sink` to
   `{"name":"neutrafi"}`. The setting is written after the streams are up,
   because WirePlumber drops a configured name that does not exist yet.

While running:

- A change of `default.configured.audio.sink` to another real sink (the user
  picked an output) moves the playback stream there. The new sink is saved as
  `previous` in the restore file, and the default is set back to `neutrafi`.
  Setting it to `neutrafi` itself is ignored,
  since Neutrafi is never a real sink.
- When the target sink is removed, the playback stream moves to `previous` when
  that sink is there, otherwise to the highest-priority remaining real sink.
  With none left it keeps running silent and reports an empty target until a
  real sink appears, which it then uses.
- A sink counts as unplugged by WirePlumber's own rule (`src/routes.rs`): the
  route that its card uses for it is not available, or no route of it is.
  "Unknown" counts as plugged in, and so does a sink without a card or without
  routes. When the target is unplugged for 300 ms, the playback stream moves as
  if the sink was removed, and the 5 s below apply. A choice of an unplugged
  sink is saved as `previous`, and gets the sound when it is plugged in within
  5 s.
- A sink that comes back within 5 s gets the sound back (`src/engine/away.rs`).
  For a sink with `device.api = bluez5` nothing plays elsewhere for the first
  2 s, because a headset that changes its profile goes away and comes back.
  `waits_for_output()` is true during that time, so the desktop fallback does
  not choose an output. A choice of the user ends the wait. A sink that was away
  for longer does not take the sound back.
- The session manager destroys the playback stream when it cannot link it at
  that moment. The stream then connects again every 500 ms, up to 6 times, before
  `is_running` turns false. The WirePlumber of Ubuntu 24.04 does this to every
  such stream for 2 s after a Bluetooth sink left.
- Names kept across time (the restore file `previous`, pin names and
  `LiveInfo.target`) use the base name without WirePlumber's `.N` suffix.
  `Graph::sink` resolves a base name to the current full node name only when
  talking to PipeWire; an exact name match wins over a base match.

`stop` and `Drop`:

- Disconnect the playback stream, restore `previous` (clearing the key when it
  was unset), and quit the loop. The restore file is deleted once the server has
  answered and no pins remain.
- A start that failed before step 4 leaves the default and the restore file
  alone. When the default cannot be written, because the session manager is
  down, the restore file stays for the next start.
- Restore only the streams whose `target.object` still points at Neutrafi.
  A stream the user moved elsewhere with a mixer keeps that new route.

`restore_after_crash(path)`:

- If the restore file exists and no `neutrafi` node exists, restores the saved
  default and every stream pin whose stream node still exists and matches the
  stored base name, then deletes the file. A default the user chose since the
  crash stays, and so does the output of an app that the user moved since: its
  target is a sink that is there, or "-1". Returns whether it restored anything. The file holds `pins`
  entries with the stream node id, base name and old `target.object` (type and
  value, or none). A stream that went away is skipped. Old files without `pins`
  still load.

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
- The loop guard is `volume::Level`. It writes only a value whose device level,
  the cube root of the linear volume, differs by more than 1e-4 from what the
  sink holds, and it reports only a change the sink made itself. A report
  before the sink is known is ignored.
- WirePlumber 0.5 honours `state.restore-props = "false"` on the sink.
  WirePlumber 0.4's Lua compares against the boolean false, so it ignores a
  property string. The capture stream also sets `device.routes = "1"`, which
  matches neither of WirePlumber 0.4's restore interests; the sink is not
  saved to or restored from the session manager's state. On reconnect, the
  engine rewrites the known device volume once the new capture stream streams.

## Application streams

While the session runs, playback streams that PipeWire connects to a real sink
are moved to `neutrafi`, including streams pinned to a device. This uses the
same `default` metadata key as `pipewire-pulse`: `target.object` holds the
sink's object serial with type `Spa:Id` on the stream's node id (`src/graph.rs`
`KEY_TARGET_OBJECT`, `src/engine/apps.rs`). On stop each stream gets back its
previous value. A stream that goes away is forgotten, so its move is not
written again. A pin to a sink that is not in the graph is left alone: the
session manager plays such a stream on the default, which is Neutrafi.

- WirePlumber saves the output of each app by the app's name and gives it to the
  app when it opens again. It routes by `target.object`, but it saves whichever of
  `target.object` and `target.node` changed last. So every move writes
  `target.object` = Neutrafi first and `target.node` = the user's sink last, and
  the app keeps its own output also when it closes before Neutrafi does. An app
  that opens while Neutrafi runs plays on that output for a moment, until its
  format is known, and is then moved.
- WirePlumber 0.4 restores a saved output as `target.node` alone, so the engine
  reads both keys.
- When the user removes the pin of a moved stream, `target.node` goes too, and
  the stream follows the default.

- Streams whose negotiated format is encoded (IEC958 or DSD) stay on their
  device and are not corrected. The classifier is `format::kind_of`. Float PCM
  ports are negotiated as subtype `dsp`, not `raw`, so `dsp` counts as PCM.
- Unlinked streams advertise the adapter's generic PCM format list, so only the
  negotiated `Format` param is used for the decision.
- `LiveInfo::moved_streams` and `passthrough_streams` count the two groups.
- The restore file holds a pin for each stream the engine moved and saves it
  before writing the move. A stream the user moves away while running is
  released from the file and keeps its new route on stop.
- Passthrough is not tested end to end. A null sink refuses IEC958
  ("no target node available"), so the classifier and the move decision are
  unit tested only. Verify on an IEC958 device before relying on it.

## WirePlumber restart

The engine survives a WirePlumber restart, which publishes a new `default`
metadata object.

- `Conn` reports `DefaultsGone` when the metadata global is removed and
  `DefaultsBack` when a metadata global is bound again.
- On `DefaultsGone` the engine stops retargeting on transient sink removal
  events. On `DefaultsBack` it waits for a sync, reconnects its own capture and
  playback streams so a new manager sees fresh nodes, and when the capture
  stream is back writes `default.configured.audio.sink` to `neutrafi`, reapplies
  the stream pins, and reconciles the streams. The restore file keeps the
  output the user had before the takeover.
- The new manager makes the devices one after the other, after its metadata. The
  engine waits up to 2 s for the output that was in use, and goes back to it
  when it appears within 5 s.
- WirePlumber 0.4 does not finish item activation for an existing node whose
  ports already have the configured format. The test harness resets the port
  configuration of existing Audio and Stream nodes before starting a new 0.4
  manager, so existing app streams and fake sinks get fresh ports there too.

## PipeWire restart

A restart of PipeWire itself breaks the engine's connection, so the session
ends: `is_running` turns false, `stop` returns at once and the restore file
stays. The desktop then starts a new session.

## Dropout counters

`dropout_snapshot()` returns `DropoutCounts { underruns, panics }` from
relaxed atomics updated only on the data path. An underrun counts a playback
block whose input is shorter than its output buffer (including an empty input);
a panic counts one caught from the processor. There is no overload count:
PipeWire's stream API exposes no xrun or processor-overload count to a stream.

Measured in the desktop app on a private PipeWire 1.6.12 (2026-12-22): idle,
start, stop, output switches, Neutrafi on and off, and PulseAudio clients
joining and leaving count nothing. One underrun counts when the graph quantum
grows while a native PipeWire client that does not set `RT_PROCESS` plays, such
as `pw-play` or `ffplay`. Such a client runs one cycle late, so in the first
larger cycle it hands over a block of the old size, and the rest of that block
is silence. A device sink gets the same short block without Neutrafi, so this
is PipeWire's behaviour for such clients, not a fault of the engine.

## Running the tests

```sh
cd rust
cargo test -p nf-audio-linux
```

Unit tests need no PipeWire. Integration tests (`tests/engine.rs`,
`tests/volume.rs`, `tests/apps.rs`, `tests/app_pins.rs`, `tests/recovery.rs`,
`tests/output_return.rs`, `tests/unplugged.rs`, `tests/slow_server.rs`,
`tests/clock_rate.rs`, `tests/route.rs`) start a **private** PipeWire and WirePlumber for each test:

- A new temp folder holds the runtime, state and config directories. The
  harness sets `XDG_RUNTIME_DIR`, `PIPEWIRE_RUNTIME_DIR`, `XDG_STATE_HOME` and
  `XDG_CONFIG_HOME` inside it, and removes `PIPEWIRE_REMOTE`, `PULSE_SERVER`
  and `DBUS_SESSION_BUS_ADDRESS` before it starts the children.
- The daemon config defines `fake-speakers` (priority 1000) and
  `fake-headphones` (priority 900) as null sinks. WirePlumber runs with its
  hardware monitors off.
- `tests/common/card.rs` is a sound card without hardware. It exports a SPA
  device whose one route says plugged in, not plugged in or unknown.
- Children are killed on drop, also when a test panics. The real desktop
  server is never contacted.
- If `pipewire` or `wireplumber` is missing, each test prints why and passes.
  Set `NF_PIPEWIRE_TESTS=require` to make that a failure (CI does this).
- Tests share a process-wide lock, so they run one at a time.
- `tests/recovery.rs` kills the private WirePlumber and starts a new one
  (`Pipe::restart_wireplumber`) while the session is live.

WirePlumber 0.4 (Ubuntu 24.04, `wireplumber` 0.4.17 with PipeWire 1.0.5):
the harness starts a private session D-Bus (WirePlumber 0.4 exits without
one) and writes the monitor switches as Lua. Tests run against 0.4 and 0.5.
A test client keeps one `default` metadata connection per thread and waits for
a round trip, because PipeWire 1.0.5 drops metadata events for a bound client
while another client's bind is pending. `tests/recovery.rs` kills its child
engine process for the crash restore test.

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
`nf_measure::install_platform` once at startup.

- **Inputs.** Every PipeWire `Audio/Source` node, except monitors and Neutrafi's
  own nodes. `uid` is `node.name`, `name` is `node.description`. Channels come
  from `audio.channels`, or from the count in `audio.position` when a node
  (a null sink, for example) reports only positions. The rate is `audio.rate`,
  else the graph clock, else 0. `available_sample_rates` is empty: the rates a
  node offers are not read. Transport: a `device.bus` of `usb`, `bluetooth` or
  `pci` maps to USB, Bluetooth or built-in; a `device.api` of `bluez5` is
  Bluetooth; a `node.virtual` node is virtual; anything else is unknown.
- **Default output.** The default sink's `node.name`, without a duplicate suffix
  such as the `.1` of a Bluetooth sink, as every other part names an output. The
  streams target the full name. While the default is
  Neutrafi's own sink, the device the live engine plays to. The engine
  publishes that target in `publish`, and it is cleared when the engine stops.
  With no live target, the call fails with a message. A check of the saved
  Correction plays on Neutrafi's own sink instead, because a stream on the
  device goes past live audio.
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
