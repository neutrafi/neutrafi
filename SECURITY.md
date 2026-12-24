# Security and privacy

## Reporting a vulnerability

Report vulnerabilities privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability**, or go to <https://github.com/neutrafi/neutrafi/security/advisories/new>. If GitHub reporting is unavailable, email security@neutrafi.com.

Do not open a public issue, discussion or pull request for a vulnerability. Do not publish exploit details or private logs in public device reports.

Include the affected component (desktop app, plugin, phone companion or local protocol), the version or commit, the platform, and steps to reproduce. A proof of concept helps.

You can expect an acknowledgement within 7 days. We aim to ship a fix or a published advisory within 90 days, and we credit reporters in the advisory unless they ask otherwise.

## Supported versions

Neutrafi is in alpha. Only the latest release and the `main` branch receive security fixes.

## Scope

In scope: the desktop app, the Monitor Correction plugin, the phone companion, and the local pairing and remote protocol (certificate pinning, QR payload, check number, WebSocket transport). Bugs in dependencies belong upstream, but tell us if Neutrafi is exposed through one.

## Privacy

Neutrafi processes playback in memory. The desktop app has no account, analytics, crash uploader or remote configuration, and no audio is uploaded. Profiles live locally under the app data directory and preferences in `config.toml` under the config directory. Room measurement recordings are saved under the app data directory so a measurement can be resumed; they stay until you clear them in Settings › Privacy, delete the profile that owns a refine recording, or 30 days pass without use and Neutrafi next starts. Nothing is recorded outside a measurement. Diagnostics contain technical device and engine state, not audio samples. The report zip from Settings › Diagnostics holds the check results, redacted logs, crash reports and system details. It is written only where you choose and is never uploaded. Review device names before sharing reports.

The phone companion talks only to a desktop on the local network or, if the user sets it up, on their Tailscale network. The pairing QR code carries the desktop certificate fingerprint, and the phone pins that certificate before the WebSocket handshake completes. With the typed code the fingerprint can come from the network, so both screens show a check number and the desktop lets the phone in only after a yes on both. Microphone capture during room measurement goes phone to desktop only, after explicit consent. See docs/protocol/LOCAL_PROTOCOL.md. The mobile app has no cloud relay or telemetry.

## Hearing safety

Software attenuation and safety limits apply only while Neutrafi is active; set physical amplifier levels appropriately. This is not a hardware hearing-protection system.
