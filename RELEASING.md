# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, confirm the final bundle ID, name and licence, and supply the signing identities and notarization profile for each platform. Do not add certificates or credentials to git.

For each release, move the `Unreleased` entries in CHANGELOG.md under a new version heading, then tag the commit `vX.Y.Z`.

## Repository settings

The repository is public, so CI runs on push and pull request and Dependabot opens grouped weekly update pull requests for Cargo, the UI and mobile npm trees, and `github-actions`. Actions are pinned to full commit SHAs, and `actionlint` and `zizmor` check `.github/workflows`.

GitHub code security has secret scanning and push protection, Dependabot alerts and automated security fixes, private vulnerability reporting, and CodeQL default setup enabled. `cargo deny check` runs in CI on every Rust change.

Still to set on GitHub:

1. Settings → Branches: protect `main`. Require a pull request and the CI checks (`test`, `frontend`, `workspace`, `msrv`, `deny`, `plugin IPC`, `mobile`). Allow administrators to bypass if you still push directly.
2. Settings → General → Social preview: upload `docs/assets/social-preview.png`.
3. Set the repository homepage once the site in `site/` is deployed.

## Desktop app

Build the macOS app with `npm run tauri:build -- --bundles app` in `rust/ui`, and the Windows installer with `rust/scripts/build-windows-installer.ps1`. A public macOS build must be signed with a Developer ID Application identity and notarized with Apple, then stapled. A development build is not Developer ID signed and is not notarized. Upload only the tested signed artifact and its SHA-256 checksum after reviewing the release report. Release automation is not yet in place and nothing here publishes a release.

## Plugin

`rust/scripts/build-plugin.sh` builds the CLAP, VST3 and AUv2 bundles and signs them ad hoc. Public distribution needs Developer ID signing and notarization of the same bundles, and a passing `auval` run (`--auval`).

## Mobile companion

Store builds go through Expo / EAS with the owner's Apple and Google accounts. Never commit signing keys.

Sparkle-style update feeds and package-manager entries are deferred until a signed public distribution exists. Do not publish placeholder URLs or checksums. Core functionality is entirely offline.
