# Security and privacy

Neutrafi processes playback in volatile memory. The desktop app has no account, analytics, crash uploader or remote configuration, and no audio is uploaded. Profiles and settings are stored locally under the app data directory. Diagnostics contain technical device and engine state, not audio samples. Review device names before sharing reports.

The phone companion talks only to a desktop on the local network. Pairing uses a QR payload that carries the desktop certificate fingerprint, and the phone pins that certificate before the WebSocket handshake completes. Microphone capture during room measurement goes phone to desktop only, after explicit consent. See docs/protocol/LOCAL_PROTOCOL.md. The mobile app has no cloud relay or telemetry.

For sensitive vulnerabilities, contact the repository maintainer privately once a public repository and reporting contact have been established. Do not publish exploit details or private logs in public device reports. A formal vulnerability reporting contact must be configured before public release.

Software attenuation and safety limits apply only while Neutrafi is active; set physical amplifier levels appropriately. This is not a hardware hearing-protection system.
