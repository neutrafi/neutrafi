# nf-devices

The platform-neutral device service. The desktop shell talks to
`service::DeviceService`, never to a platform audio API. It lists devices,
sets the default output, controls volume and mute, and sets per-app levels
where the platform allows.

- macOS: Core Audio (`src/macos.rs`, `src/macos/`).
- Windows: the MMDevice and endpoint-volume APIs (`src/windows.rs`).
- Linux: PipeWire or PulseAudio through `pactl` (`src/linux.rs`).

Whatever a platform cannot do returns `DeviceError::Unsupported`. Its message
says what is missing, so the UI can state the limit instead of pretending the
control worked. `DeviceError::code()` returns `devices.unsupported` for it.

Main entry points: `platform_backend()`, `DeviceBackend`, `DeviceService`,
`DeviceMonitor` and `FakeBackend`, the in-memory backend used by tests.

## Where it sits

Outside the audio path. It is the control plane the desktop uses to choose and
adjust outputs. Sound itself moves through the platform's own audio stack and
the Correction and Tone stages (see [ARCHITECTURE.md](../../../ARCHITECTURE.md)).

The macOS and Windows backends are behind `cfg` gates and compile only on their
own platform.

## License

AGPL-3.0-only.

## Tests

```sh
cd rust
cargo test -p nf-devices
```

The Linux backend and `FakeBackend` compile on every platform, so their tests
run anywhere.
