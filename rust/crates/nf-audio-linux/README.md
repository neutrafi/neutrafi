# nf-audio-linux

The Linux live correction engine. It runs a `StereoProcessor` between a
PipeWire sink that applications play into and the real output device. The
crate compiles only on Linux (`#![cfg(target_os = "linux")]`); macOS and
Windows builds never load libpipewire.

Status: the engine, the takeover and restore contract and the tests are in
place. Audio flow through the graph is **not verified**: the processing
integration test is `#[ignore]`d (see [Known gap](#known-gap)). The desktop
app does not use this crate yet; wiring it in is a separate change.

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

## Running the tests

```sh
cd rust
cargo test -p nf-audio-linux
```

Unit tests need no PipeWire. Integration tests (`tests/engine.rs`) start a
**private** PipeWire and WirePlumber for each test:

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

Coverage: `cargo llvm-cov --workspace --summary-only`.

## Known gap

The processing test (`processing_applies_the_gain_to_the_live_signal`) is
`#[ignore]`d. In the private graph the capture side never runs: the sine
source and the `neutrafi` sink form a group with no driver, so the capture
callback is never scheduled, and the playback stream (which waits for it)
stays silent. Checked: a playback stream scheduled directly by the real sink's
driver does run its process callback, so the playback side is fine. Tried and
not working: `DRIVER` on the capture stream (with and without a trigger from
the playback), `node.always-process`, and `node.passive`. The spec's flags are
kept. Open question for the design: the capture stream needs a driver of its
own, or the engine must trigger it on a clock.

Until this test passes, the engine's audio path is not verified.
