# nf-headphone

User-initiated headphone-correction import. The user supplies a file they
obtained themselves, and this crate turns it into an
`nf_profile::HeadphoneCorrection`.

Supported inputs:

- AutoEQ `ParametricEQ.txt`. Parsing is delegated to `nf-apo`.
- AutoEQ `GraphicEQ.txt`. Points are kept as a response table, not fitted to
  bands, so the imported curve is preserved exactly.
- Two-column `frequency,gain` or `frequency,raw` CSV or text.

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
