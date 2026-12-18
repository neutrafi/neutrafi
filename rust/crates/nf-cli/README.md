# nf-cli

The offline EQ and profile tools behind `neutrafi tools`. `ToolsCommand` is a
clap subcommand that the desktop CLI mounts, and `ToolsCommand::run` executes
it. The subcommands cover the EQ response curve, WAV processing, Equalizer APO
and JSON conversion, the demo, Profile validation, Target sampling and headphone
import.

The crate depends on `nf-eq`, `nf-apo`, `nf-target`, `nf-profile` and
`nf-headphone`. It has no audio device, control-socket or UI dependency, so it
runs without the app.

## Where it sits

Offline, outside the audio path. It exercises the same EQ, Profile and import
code the app uses (see [ARCHITECTURE.md](../../../ARCHITECTURE.md)).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-cli
```
