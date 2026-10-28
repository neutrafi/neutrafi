# Neutrafi EQ desktop shell

Tauri 2 shell for the Rust global EQ.

```sh
cd rust
CARGO_HOME=/tmp/nf-cargo cargo run -p neutrafi-desktop
```

- `ui/index.html` + `ui/app.js` are the static frontend (no npm build).
- Commands: `get_state`, `set_settings`, `apply_apo`, `export_apo`, `reset`,
  `preview_response`, `start_audio`, `stop_audio`, `restart_audio`,
  `audio_status`.
- The macOS live path uses `nf-audio-macos`; other platforms currently expose
  the EQ preview only.
- macOS will prompt for System Audio Recording. If the engine starts while the
  system is idle, Core Audio may wait for playback; start playback before
  pressing **Start system audio**.
- `tauri.conf.json` has `bundle.active: false` for the development slice; it is
  not a release packaging configuration yet.
