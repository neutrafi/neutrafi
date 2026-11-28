# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, check the project status, confirm the final bundle ID, name and licence, and supply the signing identities and notarization profile for each platform. Do not add certificates or credentials to git.

## Desktop app

Build with `npm run tauri:build` in `rust/ui`. A public macOS build must be signed with a Developer ID Application identity and notarized with Apple, then stapled. A development build is not Developer ID signed and is not notarized. Upload only the tested signed artifact and its SHA-256 checksum after reviewing the release report. Release automation is not yet in place and nothing here publishes a release.

## Plugin

`rust/scripts/build-plugin.sh` builds the CLAP, VST3 and AUv2 bundles and signs them ad hoc. Public distribution needs Developer ID signing and notarization of the same bundles, and a passing `auval` run (`--auval`).

## Mobile companion

Store builds go through Expo / EAS with the owner's Apple and Google accounts. Never commit signing keys.

Sparkle-style update feeds and package-manager entries are deferred until a signed public distribution exists. Do not publish placeholder URLs or checksums. Core functionality is entirely offline.
