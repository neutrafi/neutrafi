# nf-eq

Neutrafi's global equalizer: the filter engine behind the Tone EQ. It has
Equalizer APO's common IIR vocabulary (peaking, low and high shelf, low and high
pass, notch, band-pass and all-pass), is sample-rate aware and multichannel,
and allocates nothing after construction.

Main entry points: `EqEngine` (the runtime filter bank), `GlobalEq` (the
document: 10-band graphic EQ, up to 16 parametric bands and a preamp),
`ParametricEq`, `GraphicEq`, `response_frequencies` and the `headroom` module.

The desktop app and the Monitor Correction plugin (`nf-plugin`) use the same
coefficients, so a response shown in the UI is the one heard in the plugin.

## Where it sits

The Tone stage of the product signal path, after Correction and before Safety:
**Apps → Correction → Tone → Safety → Output** (see
[ARCHITECTURE.md](../../../ARCHITECTURE.md)). It is pure DSP: the crate has no
platform audio or UI code. Audio callbacks must follow
[REALTIME_AUDIO.md](../../../REALTIME_AUDIO.md).

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-eq
```
