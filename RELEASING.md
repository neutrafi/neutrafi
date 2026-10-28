# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, check the status report, confirm the final bundle ID/name/license, and supply a Developer ID Application signing identity and notarization profile. Do not add certificates or credentials to git.

```sh
SIGN_IDENTITY='Developer ID Application: Your Name (TEAMID)' \
NOTARY_PROFILE='neutrafi-notary' VERSION='0.1.0' \
bash scripts/package-release.sh
```

This builds a signed application and DMG, submits it to Apple, staples the ticket and prints a SHA-256 checksum. It does not publish a release. Upload only the tested signed DMG and checksum after reviewing the release report. A development ad-hoc signature is not Developer ID signing and is not notarization.

The first Homebrew Cask needs the actual release URL and checksum; do not publish placeholders. Sparkle feeds and automatic updates are deferred until a signed public distribution exists. Core functionality is entirely offline.
