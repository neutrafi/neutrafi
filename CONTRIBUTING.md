# Contributing

Build and test as described in BUILDING.md. Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and the checks for the UI (`rust/ui`) and the phone app (`mobile/`) before submitting changes. Read REALTIME_AUDIO.md before editing any audio callback or DSP.

Describe the observed behavior, proposed change, and relevant tests. Hardware reports must specify the OS, architecture, driver version, sample rate, buffer frames, output, and failure and recovery behavior. Do not claim compatibility from enumeration alone.

Never copy proprietary code, images, logos or marketing assets. Use primary API documentation for platform behavior. Never commit captured audio, personal settings, secrets or signing material. Existing user edits belong to their author; preserve unrelated changes.
