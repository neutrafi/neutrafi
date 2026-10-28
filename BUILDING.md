# Building Neutrafi

Requires macOS 14.2+, Swift 6 and the macOS SDK. A compatible Command Line Tools installation can build the core app; the XCTest suite requires Xcode. No package downloads or virtual driver installation are required. When full Xcode is installed, `scripts/build-app.sh` selects it automatically (or honors an explicit `DEVELOPER_DIR`) so it can package App Intents metadata.

```sh
bash scripts/test.sh
bash scripts/build-app.sh
open dist/Neutrafi.app
```

The app bundle contains App Intents discovery metadata at `Contents/Resources/Metadata.appintents`. The build first compiles `Sources/NeutrafiApp/AppIntents.swift` with Xcode's const-value extraction flags, then runs Xcode's `appintentsmetadataprocessor`; the generated `extract.actionsdata` is checked for `ApplyPresetIntent`, `SetMonitorVolumeIntent`, and `ToggleMonitorMuteIntent` before signing. `APP_DIR=/path/to/Neutrafi.app bash scripts/build-app.sh` can place the bundle elsewhere for inspection. Xcode 27's SwiftPM layout is supported: its product modules are read directly from the products directory, and metadata-only CRealtime typechecking uses a private temporary module map when SwiftPM does not emit one beside the products.

Runtime qualification: ad-hoc signing is sufficient for local launch and metadata discovery, but macOS 27 may reject App Intent execution from Shortcuts when the bundle has no Team ID. In that case `linkd` logs `requiresValidatedBundle` / inability to generate a bundle identity. Use a validated Developer ID or development signature with a Team ID for runtime Shortcuts testing; metadata discovery alone does not prove dispatch will work.

If only Command Line Tools are installed, a compatible toolchain may build and sign the app, but the script reports the exact missing `appintentsmetadataprocessor` tool and omits `Metadata.appintents`; newer or mismatched SDK/toolchain combinations can fail the app build itself. Install full Xcode or set `DEVELOPER_DIR` to its `Contents/Developer` directory to make the actions discoverable.

Build the application bundle before testing system audio permission. The bundle includes `NSAudioCaptureUsageDescription` and a stable identifier. The script signs development builds ad hoc. Use `SIGN_IDENTITY` for a Developer ID build. Replacing a local ad-hoc build can cause macOS to request permissions again.

The app starts disabled. It detects stereo output devices and creates a default route when you select one; manual route setup is only for advanced channel pairs. Set the physical monitor level conservatively, then enable processing. macOS presents the system audio permission dialog when capture starts. If media-key interception requires permission, the app offers an explicit permission action; command shortcuts and menu controls remain available. Any hardware sample-rate change requires an explicit choice and can interrupt other apps.

```sh
swift run neutrafi-audio-probe devices
swift run neutrafi-audio-probe stress
```

`devices` only enumerates hardware; `stress` uses generated samples in memory. Neither changes the default device or records audio.

To build Intel on Apple Silicon with the matching Xcode SDK: `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift build --disable-sandbox --triple x86_64-apple-macosx14.2 -c release`. For a packaged Intel app, pass the same target through `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer SWIFT_TARGET_TRIPLE=x86_64-apple-macosx14.2 bash scripts/build-app.sh`. Cross-compilation does not replace execution testing on an Intel Mac.
