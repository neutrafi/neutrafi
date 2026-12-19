# nf-room

The room-correction offline bench. It takes samples, text files and paths, and
returns numbers. It does no device access, audio I/O or UI work.

- `sweep`: Farina exponential sine sweep, matched inverse filter and FFT
  deconvolution to an impulse response.
- `image_source`: deterministic shoebox image-source rooms (Allen and Berkley).
- `analysis`: direct-sound detection, magnitude response, smoothing, Schroeder
  RT60 and an SNR estimate.
- `mic`: microphone calibration parsing (REW and UMIK style).
- `import`: mono WAV impulse responses and REW text exports, with line-numbered
  errors. Proprietary `.mdat` and `.req` files are rejected.
- `export`: impulse-response samples as 32-bit float WAV, written to a writer the
  caller provides.
- `design`: a preview of the minimum-phase peaking-IIR designer, with boost and
  cut caps and narrow-null protection.
- `schema`: the versioned room-profile document.

## Where it sits

Offline, outside the audio path. The live measurement in `nf-audio-macos` calls
it to deconvolve a captured sweep. The results feed the Correction stage
(`nf-correction`), which applies them to audio. See
[ARCHITECTURE.md](../../../ARCHITECTURE.md).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-room
```
