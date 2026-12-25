# nf-target

Neutrafi's authored **Preference** target curve, and the other target presets.
The curve is generated at runtime from a few parametric stages (bass shelf,
tilt, treble shelf and a fixed ear-gain bell). The crate contains no published
Harman, AutoEq or other third-party curve data.

Main entry points: `TargetParams` (the user-facing settings), `TargetPreset`,
`TargetShape`, `response_db` and `sample`. `headphone_reference_db` is what a
headphone should measure at an ear simulator; `nf-headphone` uses it to turn a
measurement into a correction. The `curve_file` and `room` modules hold the
target file format and the room-target helpers.

## Where it sits

Not on the audio path. It defines the Target: the curve the Correction stage
aims for (see the glossary term "Target" in the user guide). `nf-correction`,
`nf-profile`, `nf-room` and the desktop app use it to build and sample targets.

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-target
```
