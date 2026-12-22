# nf-apo

Equalizer APO configuration parser and exporter for Neutrafi. It reads and
writes the IIR and GraphicEQ subset that the global EQ engine (`nf-eq`) can
run.

- `parse` reads a config and rejects any Equalizer APO feature it cannot
  represent, with the line number.
- `parse_report` is the import entry point. Valid directives the engine cannot
  run (for example `Include`, `Convolution`, `Delay`) come back as
  `SkippedLine`s instead of failing the file.
- `export` writes a `GlobalEq` back to Equalizer APO text. Each graphic band is
  a `Filter` line of its own, because `GraphicEQ` would draw another curve. Two
  comments mark the graphic bands, so our own export reads back as it was.

## Where it sits

Not on the audio path. It is a file converter at the edge of the EQ: the
desktop app, `nf-headphone` (for AutoEQ `ParametricEQ` text) and the
`neutrafi tools` CLI (`nf-cli`) use it to move between Equalizer APO files and
Neutrafi's `GlobalEq`. The EQ itself runs in `nf-eq`, the EQ stage after
Correction (see [ARCHITECTURE.md](../../../ARCHITECTURE.md)).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-apo
```
