# nf-headphone

User-initiated headphone-correction import. The user supplies a file they
obtained themselves, and this crate turns it into an
`nf_profile::HeadphoneCorrection`.

Supported inputs:

- AutoEQ `ParametricEQ.txt`. Parsing is delegated to `nf-apo`.
- AutoEQ `GraphicEQ.txt`. The correction keeps every point.
- Two-column `frequency,gain` CSV or text.
- Two-column `frequency,raw` CSV or text: the measured response of a headphone.
  The correction is the difference to `nf_target::headphone_reference_db`,
  averaged over half an octave, with at most +6 dB of boost.

The Correction stage plays a `GraphicEQ` or table curve with ten bands. They
are exact at their own frequencies and approximate between them.

Parse errors carry a line number where one exists. The crate stores the SHA-256
of the original bytes and keeps no copy of the file. It bundles no headphone
profiles, fetches nothing and reads no vendor database.

Main entry points: `import_file`, `import_text`, `detect_format` and
`sha256_hex`.

## Where it sits

Not on the audio path. Its output is a Profile correction that the Correction
stage (`nf-correction`) applies. See
[ARCHITECTURE.md](../../../ARCHITECTURE.md).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-headphone
```
