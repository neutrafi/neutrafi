# Neutrafi desktop shell

Tauri 2 shell for the Rust global EQ. The frontend is React 19 + TypeScript +
Vite, styled with Tailwind CSS and shadcn/ui, in `rust/ui`.

## Development

```sh
cd rust/ui
npm install
npm run tauri:dev
```

`npm run tauri:dev` starts the Vite dev server and the Tauri window. You can
also run the two sides separately:

```sh
cd rust/ui && npm run dev
cd rust && cargo run -p neutrafi-desktop
```

The second command uses the `devUrl` from `tauri.conf.json`, so Vite must be
running. For a production-style run, build the frontend first and use the
embedded assets:

```sh
cd rust/ui && npm run build
cd rust && cargo build -p neutrafi-desktop
cd rust/ui && npm run tauri:build
```

The built binary is `rust/target/debug/neutrafi` (or `release/neutrafi`).

## Tooling

```sh
cd rust/ui
npm run typecheck
npm run lint
npm test
npm run build
npm run format:check
npm test
npx playwright install chromium
npm run test:e2e
```

## Commands

`get_state`, `set_settings`, `apply_apo`, `export_apo`, `reset`,
`preview_response`, `make_band`, `start_audio`, `stop_audio`, `restart_audio`,
`audio_status`, `profile_list`, `profile_get`, `profile_save`, `profile_delete`,
`profile_activate`, `target_sample`, `headphone_import`,
`headphone_import_text`.

Profiles are validated `nf-profile` documents written to the app data
directory as `profiles/<id>.json`, with the active id in
`profiles/active.json`. A fresh install seeds **Studio room** and **Flat**.
`target_sample` calls `nf-target`; headphone imports call `nf-headphone`.
Command failures are serialised as `{ code, message, line? }`.

The macOS live path uses `nf-audio-macos`; other platforms currently expose the
EQ preview only. macOS prompts for System Audio Recording. If the engine starts
while the system is idle, Core Audio may wait for playback; start playback
before pressing **Start system audio**.

`tauri.conf.json` has `bundle.active: false` for the development slice; it is
not a release packaging configuration yet.
