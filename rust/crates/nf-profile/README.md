# nf-profile

The versioned **Profile** document: one saved setup with an output binding, a
correction (room, headphone or none), a Target and EQ, and safety settings.
The crate defines the document, validates it, enforces the caps and loads and
saves it as JSON.

- `Profile` is the document. Its JSON field names (`camelCase`) are the on-disk
  contract, and `schemaVersion` starts at `1`.
- Newer schema versions are rejected, not reinterpreted. `migrate_value` is the
  hook for future schema changes.
- Correction is capped at +6 dB boost and −12 dB cut.
- Room data is referenced by a relative path plus SHA-256. Profiles never embed
  audio or store absolute paths.
- `export` renders a room correction as CamillaDSP 4.1 YAML or as impulse-response
  samples for the WAV writer in `nf-room`; it returns text and samples only.

## Where it sits

Not on the audio path. It is a pure document model with no audio I/O, device
access or UI work. The desktop app writes Profiles under its app data directory,
and the Monitor Correction plugin reads the same files. Audio processing reads
the values the document carries (see [ARCHITECTURE.md](../../../ARCHITECTURE.md)).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-profile
```
