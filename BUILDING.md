# Building Neutrafi

Everything lives under `rust/` (workspace, Tauri desktop app, React UI, plugin) and `mobile/` (phone companion). Requirements: a current stable Rust toolchain, Node 22+ and npm. On macOS, you need Xcode or Command Line Tools, and the live system-audio path needs macOS 14.2+. On Windows 11, you need the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#windows), and the live system-audio path needs the effect that the [installer](#windows-installer) sets up. On Linux, the live system-audio path and room measurement need PipeWire. If `~/.cargo` is not writable, set `CARGO_HOME` to a writable directory.

## Rust workspace and desktop app

```sh
cd rust/ui
npm ci
npm run build            # first: the desktop app embeds this bundle
npm run typecheck && npm run lint && npm test
(cd .. && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace)
npm run tauri:dev        # desktop app in development
npm run tauri:build      # release program, rust/target/release/neutrafi
npm run tauri:build -- --bundles app   # macOS: Neutrafi.app in rust/target/release/bundle/macos
```

`rust/scripts/test-all.sh` runs the full local gate: the UI bundle, format, clippy, Rust tests, TypeScript, lint, component tests, Playwright E2E and a Tauri build. Install the browser once with `cd rust/ui && npx playwright install chromium`. `npm run dev` runs the UI in a browser against an in-memory mock, without Tauri.

Starting live processing on macOS asks for System Audio Recording permission. The app bundle's `Info.plist` is `rust/apps/desktop/Info.plist`. A development build is not Developer ID signed and not notarized, and macOS may ask again for permission after a rebuild. On Windows and Linux, Neutrafi asks no permission for system audio or the microphone.

## Windows installer

Neutrafi changes the sound on Windows through an effect on each output, and the installer sets that effect up. Build it on Windows after `npm ci` in `rust/ui`:

```powershell
powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1
```

The installer lands in `rust\target\release\bundle\nsis`. It asks for administrator rights and is not code-signed, so SmartScreen warns the first time.

## Plugin (CLAP, VST3, AU)

```sh
cd rust
cargo xtask bundle nf-plugin --release     # CLAP
scripts/build-plugin.sh                    # also VST3 and AUv2 (needs CMake 3.21+ and network)
scripts/build-plugin.sh --install          # copy into ~/Library/Audio/Plug-Ins
```

Outputs land in `rust/target/bundled` and `rust/target/plugin-wrapper/bundled`. See `rust/crates/nf-plugin/README.md`.

## Mobile companion

```sh
cd mobile
npm ci
npm run typecheck && npm test
npx expo start
```

A development build is needed for the real pinned-TLS transport. See `mobile/README.md`.

## Offline audio fixture helper

`rust/scripts/audio-verification.py` generates and measures bounded WAV fixtures without opening audio devices. Run its tests with `python3 -I rust/scripts/test_audio_verification.py`.
