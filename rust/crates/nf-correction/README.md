# nf-correction

The dedicated **Correction** stage: room or headphone correction as a
per-channel biquad cascade, kept apart from the user's Tone EQ so one never
changes the other.

- The stage gets a conservative automatic preamp from the summed cascade
  response, so a designed boost cannot push full-scale input above 0 dBFS.
- The control thread publishes an immutable, fixed-size `CorrectionBank`
  through a lock-free single-producer, single-consumer triple buffer
  (`triple_buffer`). The audio thread only copies it.
- Bypass transitions ramp over `BYPASS_CROSSFADE_MS`. When bypassed the stage
  keeps its gain and skips the cascade, so A/B comparisons are not a level jump.

Main entry points: `CorrectionStage`, `CorrectionBank`, `triple_buffer`,
`process_chain` and `chain_headroom`.

## Where it sits

Stage one of the product signal path: **Apps → Correction → Tone → Safety →
Output** (see [ARCHITECTURE.md](../../../ARCHITECTURE.md)). The Monitor
Correction plugin (`nf-plugin`) runs it inside `process()`, and the desktop app
also depends on it. The callback rules in
[REALTIME_AUDIO.md](../../../REALTIME_AUDIO.md) apply to every audio-thread path
here.

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-correction
```

The triple buffer has a loom model check. Build it with a cfg flag:

```sh
cd rust
RUSTFLAGS="--cfg loom" cargo test -p nf-correction
```
