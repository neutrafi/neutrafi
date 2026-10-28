# Contributing

Build with Swift 6 and run `swift test` before submitting changes. Read REALTIME_AUDIO.md before editing the callback or DSP. Keep Core Audio ownership in AudioHAL, control state in NeutrafiEngine, persisted values in NeutrafiModel, and UI in NeutrafiApp.

Describe the observed behavior, proposed change, and relevant tests. Hardware reports must specify macOS, architecture, driver version, sample rate, buffer frames, route, and failure/recovery behavior. Do not claim compatibility from enumeration alone.

Never copy proprietary code, images, logos or marketing assets. Use primary API documentation for platform behavior. Never commit captured audio, personal settings, secrets or signing material. Existing user edits belong to their author; preserve unrelated changes.
