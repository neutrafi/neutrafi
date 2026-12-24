# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, confirm the final bundle ID, name and licence, and supply the signing identities and notarization profile for each platform. Do not add certificates or credentials to git.

## Versions

The desktop app, command line, Windows effect, plugin and phone app share one version, one tag and one changelog. `[workspace.package] version` in `rust/Cargo.toml` is the source, and CI checks that the other files match it. A release that changes nothing in the phone app is not sent to the app stores; the phone app then takes the next number later.

Versions are plain `MAJOR.MINOR.PATCH` numbers without a suffix, because the App Store accepts nothing else. Before 1.0.0, a new feature or a breaking change raises MINOR, and a release with only fixes raises PATCH. From 1.0.0 on, Semantic Versioning applies to the command line, the settings file, Profiles and the plugin state.

Every Windows build given to other people needs a new version: the installed effect file has the version in its name. The protocol, Profile and plugin state formats keep their own version numbers.

For each release:

1. Set the new version in `rust/Cargo.toml`, then run `python3 -I rust/scripts/check-version.py` and correct each file it names.
2. Run `cargo check --workspace` in `rust/`, and `npm install --package-lock-only` in `rust/ui` and `mobile/`, to update the lock files.
3. Move the `Unreleased` entries in CHANGELOG.md under a new version heading.
4. Commit, run `python3 -I rust/scripts/check-version.py vX.Y.Z` and tag the commit `vX.Y.Z`.

## Repository settings

The repository is public, so CI runs on push and pull request and Dependabot opens grouped weekly update pull requests for Cargo, the UI and mobile npm trees, and `github-actions`. Actions are pinned to full commit SHAs, and `actionlint` and `zizmor` check `.github/workflows`.

GitHub code security has secret scanning and push protection, Dependabot alerts and automated security fixes, and private vulnerability reporting enabled. CodeQL runs from `.github/workflows/codeql.yml`; its default setup stays off. `cargo deny check` runs in CI on every Rust change.

Still to set on GitHub:

1. Settings → Branches: protect `main`. Require a pull request and the CI checks (`test`, `frontend`, `workspace`, `msrv`, `deny`, `plugin IPC`, `mobile`). Allow administrators to bypass if you still push directly.
2. Settings → General → Social preview: upload `docs/assets/social-preview.png`.
3. Set the repository homepage once the site in `site/` is deployed.

## Desktop app

Build the macOS app with `npm run tauri:build -- --bundles app` in `rust/ui`, and the Windows installer with `rust/scripts/build-windows-installer.ps1`. A public macOS build must be signed with a Developer ID Application identity and notarized with Apple, then stapled. A development build is not Developer ID signed and is not notarized. The bundle must hold the licence notices of every library in it: generate them from `rust/Cargo.lock` and `rust/ui/package-lock.json` and open them from Settings › About. That is not built yet, and MIT, BSD, ISC and Apache-2.0 require it. Upload only the tested signed artifact and its SHA-256 checksum after reviewing the release report. Release automation is not yet in place and nothing here publishes a release.

## Plugin

`rust/scripts/build-plugin.sh` builds the CLAP, VST3 and AUv2 bundles and signs them ad hoc. Public distribution needs Developer ID signing and notarization of the same bundles, and a passing `auval` run (`--auval`).

## Mobile companion

Store builds go through Expo / EAS with the owner's Apple and Google accounts. Never commit signing keys.

Sparkle-style update feeds and package-manager entries are deferred until a signed public distribution exists. Do not publish placeholder URLs or checksums. Core functionality is entirely offline.
