# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, check the project status, confirm the final bundle ID, name and licence, and supply the signing identities and notarization profile for each platform. Do not add certificates or credentials to git.

For each release, move the `Unreleased` entries in CHANGELOG.md under a new version heading, then tag the commit `vX.Y.Z`.

## Making the repository public

CI jobs skip themselves while the repository is private and start on their own once it is public. Several GitHub settings need a public repository (or a paid plan), so set them when you flip visibility:

1. Run `cargo deny check` in `rust/` and fix every failure, so the first public CI run passes.
2. Settings → Code security: enable private vulnerability reporting (SECURITY.md links to it), secret scanning and push protection.
3. Settings → Branches: protect `main`. Require a pull request and the CI checks (`test`, `frontend`, `workspace`, `deny`, `plugin IPC`, `mobile`). Allow administrators to bypass if you still push directly.
4. Settings → General → Social preview: upload `design/brand/logo/banners/github-social-preview-1280x640.png`.
5. Set the repository homepage once the site in `site/` is deployed.
6. Turn Dependabot version updates on: delete every `open-pull-requests-limit: 0` line in `.github/dependabot.yml`.

## Desktop app

Build with `npm run tauri:build` in `rust/ui`. A public macOS build must be signed with a Developer ID Application identity and notarized with Apple, then stapled. A development build is not Developer ID signed and is not notarized. Upload only the tested signed artifact and its SHA-256 checksum after reviewing the release report. Release automation is not yet in place and nothing here publishes a release.

## Plugin

`rust/scripts/build-plugin.sh` builds the CLAP, VST3 and AUv2 bundles and signs them ad hoc. Public distribution needs Developer ID signing and notarization of the same bundles, and a passing `auval` run (`--auval`).

## Mobile companion

Store builds go through Expo / EAS with the owner's Apple and Google accounts. Never commit signing keys.

Sparkle-style update feeds and package-manager entries are deferred until a signed public distribution exists. Do not publish placeholder URLs or checksums. Core functionality is entirely offline.
