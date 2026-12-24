# Neutrafi Remote Protocol v1

**Status:** stable v1, 2026-11-18. **Protocol name:** `neutrafi.remote`.
**Wire schema version:** `1`.

**Licence.** This specification prose is licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (SPDX:
`CC-BY-4.0`). The JSON Schema, example messages and reference code in
[`docs/protocol`](https://github.com/neutrafi/neutrafi/tree/main/docs/protocol)
are licensed `MIT OR Apache-2.0` (SPDX: `MIT OR Apache-2.0`). You may implement the protocol without a licence from
the Neutrafi project; the licence grants are for the artefacts here.

The mobile companion is a separate MIT/Apache-2.0 client. Nothing in this
protocol requires or permits linking AGPL-3.0 desktop code into the companion.

---

## 1. Scope

The Neutrafi Remote Protocol (NFRP) lets a phone on the same local network:

* mirror the desktop master volume, mute, main switch, bypass state,
  active profile, outputs and headroom;
* change those controls with explicit commands;
* join a desktop room survey as a measurement microphone, receive position
  guidance and upload short PCM captures.

It does **not** carry desktop playback audio, processed audio, profile files,
measurement data for other devices, accounts, firmware or updates. The phone
never processes desktop audio.

### 1.1 Conformance language

`MUST`, `MUST NOT`, `SHOULD`, `SHOULD NOT` and `MAY` are used as in RFC 2119.
A v1 implementation is conformant when it:

1. discovers or accepts a peer endpoint per §3–§4;
2. completes the TLS, `hello`, `auth` handshake per §6;
3. parses and emits the JSON envelope in §5 with an unknown-field-tolerant
   reader;
4. obeys §9 and the applicable limits in §11;
5. reports errors per §10.

### 1.2 Design constraints

* **LAN only.** No relay, cloud, account or telemetry.
* **Explicit pairing.** The desktop shows a QR code and a 6-digit code while
  pairing is armed. The phone authenticates with that artefact.
* **Small surface.** Control and survey capture only.
* **Versioned.** A breaking change bumps the schema and the mDNS TXT `v`.
* **No silent downgrade.** Unknown versions are rejected, not guessed.

---

## 2. Architecture

```text
 ┌────────────┐   mDNS _neutrafi._tcp   ┌────────────┐
 │  Phone app │ ────────────────────────▶ │  Desktop   │
 │  NFRP v1   │   wss + pinned cert       │  NFRP v1   │
 │            │ ◀────────────────────────▶ │            │
 └────────────┘   JSON control / survey    └────────────┘
                         │
                         └── capture PCM travels phone → desktop only
```

The desktop is the WebSocket **server** and the source of truth. The phone is
the client. Server events are authoritative; client commands are requests and
always receive an `ack` or `error`.

---

## 3. Discovery

### 3.1 DNS-SD service

The desktop advertises DNS-SD service type:

```text
_neutrafi._tcp.local.
```

Suggested instance label: `<desktop name>._neutrafi._tcp.local.` (UTF-8
allowed). Default port: **47931**. The service is advertised while Remote is
on, also before the first phone is paired. It MUST NOT be advertised on the
public internet.

The desktop listens on one private IPv4 address, and mDNS and the QR code hold
that address. It is the address of the default route. A VPN tunnel, or a
network of virtual machines or containers without the default route, is used
only when the computer has nothing better.

When the computer has a Tailscale address, the desktop listens on it as well,
on the same port. A phone away from the local network reaches the desktop
there by manual entry (§3.3), with the same pairing, pin and encryption.
Internet providers use Tailscale's range `100.64.0.0/10` too, so the desktop
listens only on an address in it that is a network of its own (`/32`) and not
a dial-up link.

The desktop closes a connection from any peer that is not loopback, link-local,
private (RFC 1918, or unique-local IPv6) or in `100.64.0.0/10`.

### 3.2 TXT record fields

| Key | Required | Example | Meaning |
|---|---|---|---|
| `v` | yes | `1` | NFRP wire version. |
| `name` | yes | `Studio Mac` | Human-readable desktop name. |
| `pair` | yes | `1` | `1` while a pairing window is armed, else `0`. |
| `fp` | yes | `sha256:9f86d0…` | Lowercase hex SHA-256 of the DER leaf certificate (64 hex chars after the prefix). |
| `path` | no | `/v1` | WebSocket path. Default `/v1`. |
| `proto` | no | `wss` | Transport. Only `wss` is valid in v1. |
| `model` | no | `Neutrafi 2.4.0` | Desktop app version, for display. |
| `survey` | no | `1` | `1` while a survey accepts a phone mic. |

TXT values are UTF-8 strings. A value longer than 255 bytes is invalid. The
`fp` value is the pin; see §4.2. Clients SHOULD tolerate unknown TXT keys.

### 3.3 Resolution and fallback

1. Browse `_neutrafi._tcp` and resolve `host`/`port`/TXT.
2. Prefer the QR payload from §4.1 when the user just scanned it; it carries
   host, port, pin and a one-time token and does not depend on mDNS.
3. Manual entry (host or IP + port + 6-digit code) is required when mDNS is
   blocked, and must be reachable from the Pair screen.

mDNS is convenience discovery, not authentication: any device on the network can
answer with its own address and pin. The pin from the QR code is trustworthy,
because the user took it from the desktop's screen. A pin from mDNS is not, so
pairing with the typed code also needs the check number of §6.1.

---

## 4. Pairing

### 4.1 Desktop display

While pairing is armed (the default window: **120 s**), the desktop displays:

* a QR code containing the pairing URI below;
* the same 6-digit code for manual entry;
* the desktop name and the local address(es) currently reachable.

The 6-digit code and the one-time token refer to the **same** pairing session.
Either may be used once. Regenerating the code invalidates the earlier QR and
code.

### 4.2 QR payload

The QR encodes an absolute URI (not JSON):

```text
neutrafi://pair?v=1&host=192.168.1.24&port=47931&fp=sha256%3A9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08&token=2sF9q…
```

Query parameters (application/x-www-form-urlencoded; percent-encode values):

| Name | Required | Meaning |
|---|---|---|
| `v` | yes | `1`. |
| `host` | yes | IPv4, IPv6 literal, or `.local` host. IPv6 uses bracketed URI form in `host`? Send the bare address; the client brackets it for the URL. |
| `port` | yes | 1–65535. |
| `fp` | yes | `sha256:<64 lowercase hex>` of the DER leaf certificate. |
| `token` | yes | One-time pairing token, ≥ 32 bytes of CSPRNG output, base64url without padding. |
| `name` | no | Desktop display name. |

Local-network hosts are limited to:

* names ending in `.local` (case-insensitive, valid DNS-style labels), and
  `localhost`;
* IPv4 loopback `127.0.0.0/8`, RFC 1918 private `10.0.0.0/8`,
  `172.16.0.0/12` and `192.168.0.0/16`, link-local `169.254.0.0/16`, and
  shared private/VPN `100.64.0.0/10` (used by Tailscale and similar VPNs).
  IPv4 literals are strict dotted decimal: leading zeros (for example
  `010.0.0.1`), octal or other numeric forms are refused;
* IPv6 loopback `::1`, link-local `fe80::/10` and unique-local `fc00::/7`.
  IPv4-mapped or IPv4-compatible IPv6 addresses are refused (for example
  `::ffff:192.168.1.1` or `::ffff:7f00:1`).

Clients MUST reject a URI whose version is not supported, whose `fp` is not a
pinned-format SHA-256, or whose host is outside these local ranges (including
lookalike names such as `10.0.0.1.example.com`). Clients MUST NOT fetch
`http(s)` URLs from a QR payload. Manual host entry MUST apply the same local
host ranges with a plain message.

### 4.3 Manual code

The 6-digit decimal code is an *authentication secret*, not an endpoint.
The phone learns the endpoint from mDNS or manual host entry, then sends the
code in `auth` with method `pairing_code`. Rules:

* code space is `000000`–`999999` (20 bits of entropy at best);
* one code per armed pairing session, valid at most **120 s**;
* at most **5 failed attempts** per source address per minute, then HTTP-like
  backoff and the pairing session must be re-armed on the desktop;
* after 5 wrong codes against one session, invalidate that session;
* a right code burns the code and the QR token, and starts the check of §6.1. It
  gives no token by itself: a device between the two can also learn the code;
* the desktop asks its user to allow the phone, and both screens show the same
  check number;
* the desktop MUST show which phone paired and offer **Forget**.

### 4.4 Tokens and storage

On success, which for a typed code means after both users agreed (§6.1), the
server returns:

* `sessionToken` — short-lived (default 600 s), used to resume after a
  transient disconnect;
* `pairingToken` — long-lived (until forgotten on either side), returned
  exactly once. The phone stores it in the platform secure store (iOS
  Keychain, Android Keystore-backed storage), never in plain `AsyncStorage`.

The desktop stores only a hash (SHA-256) of the pairing token and a label for
the phone. Tokens are opaque strings of at least 32 bytes CSPRNG, base64url
without padding, and are compared in constant time.

Forget removes the pairing on both sides. The phone MUST also forget on a
certificate-pin change (§12). While connected, pressing Forget on the phone
sends `forget_device` (§7.1); the desktop removes the device row and closes the
connection. When the phone cannot tell the desktop (for example it is offline),
it clears its own token and pin and the UI says the desktop still lists the
phone until it is removed there. When the desktop forgets the phone, it drops
every session token of that device, refuses further commands and closes any
open connection of that device; the phone clears its stored token and pin and
returns to pairing with a plain reason. Only an explicit refusal of the token
(`pairing_invalid` or `pairing_expired`) clears the pairing; a network error
never does.

---

## 5. Message format

All control messages are one UTF-8 JSON object per WebSocket text frame.
Messages MUST NOT be batched in one frame. Binary frames are reserved for the
capture transport in §8.3.

### 5.1 Envelope

```json
{
  "protocol": "neutrafi.remote",
  "version": 1,
  "id": "c-8f0f2d",
  "type": "set_volume",
  "payload": { "volume": 68 }
}
```

| Field | Type | Required | Meaning |
|---|---|---|---|
| `protocol` | string | yes | Exactly `neutrafi.remote`. |
| `version` | integer | yes | Exactly `1` in this document. |
| `id` | string | yes | Sender-scoped message id, 1–64 chars of `A-Z a-z 0-9 _ . : -`; unique for the connection. |
| `type` | string | yes | One of the types in §7. |
| `payload` | object | yes | Type-specific object; `{}` when the type has no arguments. |

The reader MUST ignore unknown object fields (they may be added in a future
minor revision). It MUST reject unknown `type` values and unknown enum values
with `unknown_message` / `invalid_argument` rather than guessing. Arrays are
order-significant only where stated.

The JSON Schema is
[`schema.json`](https://github.com/neutrafi/neutrafi/blob/main/docs/protocol/schema.json).
Examples are in
[`examples/`](https://github.com/neutrafi/neutrafi/tree/main/docs/protocol/examples).

### 5.2 Correlation

* Client request ids are chosen by the client and are not reused on the same
  connection.
* Every request receives exactly one `ack` **or** one `error` whose
  `payload.replyTo` equals the request `id`.
* Server events (`state`, `position_guidance`, `capture_request`,
  `capture_result`, `survey_ended`) carry their own unique `id` and no
  `replyTo`.
* `state.seq` is a monotonically increasing snapshot number for the desktop
  session. A gap means the client missed a coalesced event; v1 has no resync
  message, so the client MUST discard the stale snapshot and use the next
  `state` it receives. The server sends a fresh `state` after `auth_ok` and
  after every accepted mutation.

### 5.3 Versioning

`version` is the wire major. Changes that only add optional fields do not bump
it. A change that removes/renames a field, changes units, or changes command
semantics bumps it. Version mismatch produces:

```json
{
  "protocol": "neutrafi.remote",
  "version": 1,
  "id": "s-1",
  "type": "error",
  "payload": {
    "code": "unsupported_version",
    "message": "Neutrafi Remote supports protocol version 1.",
    "retryable": false
  }
}
```

The server closes with WebSocket close code `1002` after sending it.

**Capability names (v1.3).**

> Readers MUST ignore capability strings they do not know, in `hello`,
> `hello_ack` and `auth_ok`. All other enums stay strict.

The effective set for a session is the intersection, reported in
`auth_ok.capabilities`. A feature is used only when it is in that set.

**Compatibility:** builds made before this change still reject the new names.
Neutrafi has not shipped a public release, so the rule lands now; the desktop
and phone must update in the same release. After the first public release, a
change like this would need a wire-major bump.

---

## 6. Handshake

```text
Phone                                          Desktop
  │ ── TLS connect, verify leaf SHA-256 pin ──▶ │
  │ ── hello ─────────────────────────────────▶ │
  │ ◀──────────────────────────── hello_ack ── │
  │ ── auth (pairing token / code / session) ─▶ │
  │            (a code: the steps of §6.1)      │
  │ ◀─────────────────────────────── auth_ok ── │
  │ ◀───────────────────────────────── state ── │
  │ ── set_volume ────────────────────────────▶ │
  │ ◀────────────────────────────────── ack ─── │
  │ ◀───────────────────────────────── state ── │
```

1. Open `wss://<host>:<port><path>` with SNI `<host>` (or the IP). Validate the
   leaf certificate SHA-256 against the pin before sending anything. See §4.2
   and §12.3.
2. Send `hello`. It announces client name, version, platform and capabilities.
3. Receive `hello_ack`. Verify `protocolVersion` is supported and that the
   capabilities you need are present.
4. Send `auth`:
   * first pairing: `method: "pairing_token"` with the QR `token`, or
     `method: "pairing_code"` with the 6-digit code, which `auth_ok` answers
     only after the check of §6.1;
   * reconnect: `method: "session_token"` with the last `sessionToken`, or
     `method: "pairing_token"` with the stored long-lived token.
5. On `auth_ok`, store the returned tokens as §4.4 requires. If `pairingToken`
   is present, this was a first pairing.
6. The server sends a `state` snapshot immediately after `auth_ok`.
7. Timeouts: **10 s** to `hello_ack`, **10 s** to `auth_ok`, or to each
   desktop message of §6.1 until the check number shows. From then on the
   question has its own limit of 60 s. The desktop sends a WebSocket Ping every
   10 s on a quiet connection and closes the connection after 30 s with no
   inbound frame of any kind. Any received frame counts as life, including
   capture uploads and mic-stream frames, so a long transfer is not cut off. The
   phone answers pings and closes the socket if its own ping fails or no pong
   arrives for 30 s (Android uses OkHttp's 10 s ping interval; iOS sends a ping
   every 10 s). Either side MAY close with `1001`/`408` semantics when the
   handshake stalls.
8. Reconnect: when the connection drops, the phone stops recording and leaves
   the survey locally, discards the partial point, clears a held bypass, keeps
   the last state visible with controls disabled and shows "Desktop
   disconnected". With a stored pairing token and certificate pin, it retries
   automatically while in the foreground after 1, 2, 5 and 10 s, then every
   20 s. It tries immediately when the app returns to the foreground or the
   user presses Reconnect, and never runs two attempts at once. Retrying stops when the
   user forgets the pairing, in the demo desktop, and after an explicit
   refusal of the token (`pairing_invalid` or `pairing_expired`), which
   clears the stored token and pin and returns to pairing. A network failure
   never clears the stored pairing. The badge reads Connecting only while an
   attempt is running, otherwise Offline.
9. A phone has one connection. When it signs in again, the desktop closes its
   older ones with `1000` at once, without the wait of step 7. What the new
   connection did already goes on: its place in the survey, its mic stream and
   a bypass that it holds.

`hello_ack` deliberately does not reveal whether a guessed pairing token
exists beyond the `auth` result.

### 6.1 Check number for a typed code

The phone may have the pin from mDNS, so it can be connected to another device
that passes the code on to the real desktop. Both sides therefore show a number
that depends on the certificate each of them sees, and both users confirm that
it is the same.

```text
Phone                                          Desktop
  │ ── auth (pairing_code) ───────────────────▶ │  burns the code
  │ ◀──────────────────── pairing_commitment ── │  fixes nonceD
  │ ── pairing_nonce ─────────────────────────▶ │  nonceP
  │ ◀──────────────────────── pairing_reveal ── │  nonceD
  │   both show the number and ask their user   │
  │ ── pairing_confirm ───────────────────────▶ │  "Yes" on the phone
  │ ◀─────────────────────────────── auth_ok ── │  after "Allow" as well
```

1. After a right code, the desktop makes 32 random bytes `nonceD` and sends
   `pairing_commitment`: SHA-256 of the text
   `neutrafi.remote pairing commitment v1` followed by `nonceD`.
2. The phone makes 32 random bytes `nonceP` from a cryptographic source and
   sends `pairing_nonce`. It MUST NOT send them before it has the commitment.
3. Only then does the desktop send `nonceD` in `pairing_reveal`. The desktop
   accepts one `pairing_nonce` per code.
4. The phone checks `nonceD` against the commitment. When they do not match, it
   MUST close the connection, store nothing and tell its user.
5. Both compute the check number: SHA-256 of the text
   `neutrafi.remote pairing number v1` followed by the pin, `nonceP` and
   `nonceD`; the first 8 bytes as a big-endian unsigned integer, modulo
   1 000 000; six decimal digits with leading zeros, shown as `123 456`. The
   desktop uses the hash of its own certificate, the phone the hash of the
   certificate its TLS connection really has.
6. The desktop shows the phone's name and the number and asks its user to allow
   the phone. The phone shows the number and asks whether the desktop shows the
   same one.
7. "Yes" on the phone sends `pairing_confirm`. The desktop makes the tokens,
   stores the phone and sends `auth_ok` only after both "Allow" and
   `pairing_confirm`, in either order.
8. "Don't allow" ends the pairing with `permission_denied`. "No" on the phone
   closes the connection. A connection that ends takes the question away on the
   desktop. Either way, the phone needs a new code.

The texts are ASCII without a terminator. The pin and both nonces are 32 raw
bytes each, not hexadecimal text, so the input has one length and one reading.
[`examples/pairing_number.jsonl`](https://github.com/neutrafi/neutrafi/blob/main/docs/protocol/examples/pairing_number.jsonl)
has worked examples.

The order of steps 1 to 3 is what makes six digits enough. The desktop is bound
to `nonceD` before it sees `nonceP`, and the phone chooses `nonceP` before it
sees `nonceD`, so a device in between cannot search for nonces that give both
sides the same number: it has one chance in a million for each code. An
implementation MUST keep this order.

Until `auth_ok`, the connection is not signed in: the desktop answers every
other command with `not_authenticated`. Until its user has said "Yes" and
`auth_ok` has come, the phone stores nothing, shows no state of the desktop,
sends no command and opens no microphone. An `auth_ok` that comes before the
"Yes" has no effect until then.

The question ends by itself after 60 s with `pairing_expired`. There is one at a
time: while it is open, the desktop refuses the code of another phone with
`not_available` and does not use that code up. An `error` that ends the pairing
carries the `id` of the `auth` in `replyTo`, and the desktop closes the
connection after it.

---

## 7. Messages

### 7.1 Client → server

#### `hello`

| Field | Type | Required | Notes |
|---|---|---|---|
| `clientName` | string | yes | User-visible phone name, 1–64 chars. |
| `clientVersion` | string | yes | App version, 1–32 chars. |
| `platform` | `"ios"` \| `"android"` \| `"other"` | yes | |
| `capabilities` | array of `"control"` \| `"survey_mic"` \| `"remote_actions"` \| `"mic_stream"` \| `"motion"` \| `"switch_output"` | `"phone_log"` | yes | What the app can use. May be empty. Unknown names are ignored (§5.3). |

#### `auth`

| Field | Type | Required | Notes |
|---|---|---|---|
| `method` | `"pairing_token"` \| `"pairing_code"` \| `"session_token"` | yes | |
| `token` | string | when method is a token | Pairing token or session token, base64url. |
| `code` | string | when method is `pairing_code` | Exactly six ASCII digits. |
| `deviceName` | string | no | Label shown on the desktop for a new pairing. |

An `auth` with an invalid combination is `invalid_argument`. Wrong or expired
credentials are `pairing_invalid` / `pairing_expired` with `retryable: false`. A
right `code` is answered with `pairing_commitment`, not `auth_ok` (§6.1).

#### `pairing_nonce`

| Field | Type | Required | Notes |
|---|---|---|---|
| `nonce` | string | yes | `nonceP`: 32 random bytes, 64 lowercase hex characters. |

Answered with `pairing_reveal`. Valid once, after `pairing_commitment` (§6.1);
otherwise it is refused with `invalid_argument`.

#### `pairing_confirm`

```json
{}
```

The user of the phone saw the same number on the desktop (§6.1). Valid once,
after `pairing_reveal`. The desktop answers with `auth_ok` when its user has
allowed the phone too.

#### `set_volume`

```json
{ "volume": 68 }
```

`volume` is 0–100 inclusive, linear in the desktop master control, not dB.
Fractional values are allowed (one decimal shown). The desktop clamps to its
implementation range and echoes the applied value in the next `state`. This
command never changes mute.

The desktop applies it through the same control as its volume keys and menu
bar: the default output's own volume when the device allows writes (for
example a USB DAC), otherwise Neutrafi's software volume. A device write that
fails is answered with `not_available`.

#### `set_mute`

```json
{ "mute": true }
```

Sets mute. When `mute` is true, volume remains unchanged but the output is
muted. Setting `mute: false` restores volume; it never changes the main switch.
Like `set_volume`, it uses the device's own mute when writable, otherwise
Neutrafi's software mute.

#### `set_neutrafi`

```json
{ "enabled": true }
```

Turns the desktop's main switch, named Neutrafi, on or off. Off takes the
correction, the target and the user's EQ out of the sound. It never changes
bypass: turning Neutrafi off while bypassed leaves `bypassed` true until
release, and the UI shows both. A command to disable while a bypass hold is active is rejected with
`not_available` and `retryable: true` if the desktop enforces hold-to-bypass
exclusivity; otherwise it succeeds and release restores enabled state.

#### `bypass_hold`

```json
{}
```

Momentary A/B. Bypasses the correction and the user's EQ while held; it MUST NOT
set `neutrafiEnabled` to false. Idempotent: a second hold while already held is
`ack`ed and does not extend beyond the release. When the phone that started the
bypass disconnects, the desktop ends it. A bypass that the desktop or another
phone started goes on.

#### `bypass_release`

```json
{}
```

Ends a hold and restores the sound from before it. If no hold is active,
`ack` with no state change. Releasing never turns on a main switch that was
off before the hold.

#### `forget_device`

Since v1.4; additive in wire v1.

```json
{}
```

Asks the desktop to remove this authenticated phone from its paired-device
store. This also drops every session token of the device and closes the
connection after the `ack`. An older desktop answers `unknown_message`; the
phone still clears its own stored token and certificate pin, and the UI says
the desktop still lists the phone until it is removed there. On the desktop,
forgetting a device from its UI drops the device's sessions, refuses
`session_token` and `pairing_token` for it and closes its open connection
promptly, ending any survey, capture or microphone stream as on a normal
disconnect.

#### `switch_profile`

```json
{ "profileId": "prf_studio" }
```

Activates an existing profile. Unknown ids are `not_available` and do not
change the active profile. Switching profiles may change `output`
and the active correction as a side effect; the resulting `state` shows all of
it. It never changes `neutrafiEnabled`.

#### `switch_output`

Since v1.5; only when `switch_output` is in the session's capabilities.

```json
{ "deviceId": "dev_headphones" }
```

Switches the desktop's default output to a device in `state.outputs`. It uses
the same permission, control rate limit, `ack`, error handling and `state`
publish as `switch_profile`. The desktop applies it on the same path as
choosing an output in its Outputs page: the device's bound Profile, the saved
last chosen output and the fallback rules behave the same. Unknown, vanished
or disconnected devices are `not_available` (retryable, with `deviceId` in
`details`), change nothing and the phone shows the message. An older desktop
answers `unknown_message`; an older phone never sends it.

#### `phone_log`

Since v1.6; only when `phone_log` is in the desktop's `auth_ok.capabilities`.

```json
{ "text": "2026-12-19T10:00:00.000Z info pair.started\n" }
```

The phone's own event log: one line per event, `<ISO time> <level> <event>
<detail>`. The phone redacts it before sending: no IP addresses, pairing codes,
tokens, keys or audio. `text` is UTF-8 and 1 to 131072 bytes; the phone sends
at most the newest 64 KiB. Oversize text is `invalid_argument`, and a phone
that has not authenticated gets `not_authenticated`.

The desktop redacts the text again and saves it in its log folder as
`phone.log.<YYYY-MM-DD>` (UTC day), next to `neutrafi.log.<YYYY-MM-DD>`. A later
send on the same day replaces that file, because each send holds the phone's
whole recent log. The reply is `ack`; a desktop that cannot save the file
answers `not_available`. An older desktop answers `unknown_message`; an older
phone never sends it.

#### `survey_join`

```json
{ "surveyId": "srv_room01", "role": "phone_mic" }
```

Joins an in-progress survey. `surveyId` is optional: when omitted the desktop
assigns its active survey, if exactly one is running. Joining is refused with
`survey_not_active` when none is running, and with `permission_denied` when
the desktop's survey does not accept a phone mic. A successful join is
`ack`ed and followed by `position_guidance`, whose `surveyId` names the survey
the phone is in. The phone must not start streaming until it receives
`capture_request`. The desktop leads the survey: a join never brings a
`capture_request`; the desktop sends one when it wants a recording (§8.2).

#### `survey_leave`

Since v1.4; additive in wire v1.

```json
{}
```

Leaves whichever survey this authenticated phone joined. The server `ack`s,
stops any open mic stream as on a disconnect (`reason: "disconnected"`),
clears the phone's joined state and tells the desktop the phone left so a
pending capture stops waiting. The connection stays open for control. An older
desktop answers `unknown_message`; the desktop learns of the leave when the
socket closes.

#### `capture_ready`

Sent after the phone has started recording for a `capture_request`, immediately
before uploading. It is the desktop's cue to play the sweep: waiting for the
phone to start recording first removes the race where the sweep is played into
a capture that has not begun. The desktop acknowledges it with `ack` and then
plays a pre-roll, the sweep and a tail on its output. This message is additive
in wire v1; a client that never sends it keeps the old flow, and an older server
answers `unknown_message` without corrupting the point.

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | Matches the joined survey. |
| `pointId` | string | yes | Matches `capture_request.pointId`. |
| `capturedAtMs` | integer | no | Phone clock timestamp, display/diagnostics only. The desktop never uses it to locate the sweep. |

A `capture_ready` for a point that is not current, or from a phone that was not
asked for it, is `capture_rejected`, and so is its `capture_upload`. The
message is idempotent while playback/upload is in flight.

#### `capture_upload`

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | Matches the joined survey. |
| `pointId` | string | yes | Matches `capture_request.pointId`. |
| `sequence` | integer | yes | 0-based, contiguous per point. |
| `sampleCount` | integer | yes | Number of f32 samples in this chunk. |
| `pcmBase64` | string | yes | Standard base64 (with padding) of little-endian f32 samples. |
| `sha256` | string | yes | Lowercase hex SHA-256 of the **decoded bytes** in this chunk. |
| `final` | boolean | yes | True on the last chunk for this point. |

Chunks MUST be ≤ `maxChunkBytes` decoded bytes (default 64 KiB) and ≤ 32 768 f32 samples (128 KiB). A point is
complete when the desktop has a contiguous sequence starting at 0, the declared
total duration, and the final chunk. Duplicate `sequence` numbers are
idempotent only when the payload hash matches; a mismatching duplicate is
`invalid_argument`. Full rules in §8.

#### `remote_action`

Since v1.3; only when `remote_actions` is in the session's capabilities.

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `revision` | integer | yes | The `remote_view.revision` the user acted on. |
| `action` | enum | yes | See table. |
| `value` | object | no | Action-specific, see table. |

| Action | `value` | Effect |
|---|---|---|
| `confirm_setup` | — | Accept the detected devices |
| `choose_area` | `{ "area": "seat" \| "sofa" }` | Where the mic is guided (before capture only) |
| `start_capture` | — | Tap-to-capture when automatic capture is off |
| `retry` | — | Repeat the current capture, or the check on `apply` |
| `skip` | — | Skip the current spot, or finish without the check on `apply` |
| `stop_here` | — | End measuring with the spots taken |
| `continue` | — | Move on from `speakers`, `levels`, `area`, `results`, `target` or `strength`, or from the result on `apply`, as Continue does on the desktop; offered only when the desktop would move on |
| `remove_spot` | `{ "pointId": string }` | Plain removal chosen by the user; the desktop never proposes it from a position (R2) |
| `pick_target` | `{ "targetId": string }` | Choose a room target: a card id, or a saved target's `saved:<n>` id |
| `fine_tune` | `{ "bassDb": number, "trebleDb": number }` | Target fine-tune |
| `set_addon` | `{ "addon": "night" \| "dialogue", "enabled": boolean }` | Target add-ons |
| `set_strength` | `{ "strength": "gentle" \| "normal" \| "strong" }` | Correction strength |
| `ab_select` | `{ "side": "a" \| "b" }` | Level-matched compare |
| `blind_answer` | `{ "trialId": string, "answer": "x" \| "y" }` | Blind test |
| `keep_previous` | — | Keep the previous profile after a worse verification |
| `apply` | — | Save and activate |

Replies: `ack`, or `error` with `invalid_argument` (unknown action, bad value),
`not_available` (action not in the current `actions`), or `stale_view` (new
code: `revision` is older than the current view, or the desktop took the same
action with the same value on it less than 1 s ago, as after a double tap;
retryable; the phone redraws from the next `remote_view`). Rate: counts as a control command (§11.2).

#### `mic_stream_stop`

Since v1.3; only when `mic_stream` is in the session's capabilities.

`{ surveyId, streamNo, reason? }`. The sender stops at once; the receiver
discards later frames for that stream without an error, because they can still
be on their way. Also sent server → client (§7.2).

#### `motion_state`

Since v1.3; only when `motion` is in the session's capabilities.

`motion_state` (client → server event, no reply): `{ surveyId, still: boolean }`,
sent on change and at most 10 per second. "Still" is a threshold on motion
magnitude over about 1 s. The desktop may combine it with
acoustic stillness. The phone app does not offer `motion` yet: it neither
advertises the capability in `hello` nor sends `motion_state`.

### 7.2 Server → client

#### `hello_ack`

| Field | Type | Required | Notes |
|---|---|---|---|
| `serverName` | string | yes | Desktop/session name. |
| `desktopName` | string | yes | Same value for display; retained separately for future multi-server use. |
| `protocolVersion` | integer | yes | Exactly `1`. |
| `authMethods` | array of auth method names | yes | Advertised methods. |
| `capabilities` | array of capabilities | yes | Server-side support. Includes `switch_output` from v1.5 and `phone_log` from v1.6. |

#### `pairing_commitment`

| Field | Type | Required | Notes |
|---|---|---|---|
| `commitment` | string | yes | SHA-256 that fixes `nonceD`, 64 lowercase hex characters (§6.1). |

#### `pairing_reveal`

| Field | Type | Required | Notes |
|---|---|---|---|
| `nonce` | string | yes | `nonceD`: 32 random bytes, 64 lowercase hex characters (§6.1). |

#### `auth_ok`

| Field | Type | Required | Notes |
|---|---|---|---|
| `sessionToken` | string | yes | Short-lived resume token. |
| `pairingToken` | string | no | Present only on first pairing. |
| `expiresInSec` | integer | yes | Session token lifetime, 60–86400. |
| `desktop` | object | yes | `{ "name": string, "appVersion": string }`. |
| `capabilities` | array of capabilities | yes | Effective session capabilities. |

#### `ack`

| Field | Type | Required | Notes |
|---|---|---|---|
| `replyTo` | string | yes | The request `id`. |
| `requestType` | string | yes | The request `type`, for logs. |
| `ok` | boolean | yes | Must be `true`; failures use `error`. |

#### `error`

| Field | Type | Required | Notes |
|---|---|---|---|
| `code` | string enum | yes | §10. |
| `message` | string | yes | Human-readable, safe to show on the phone. Never contains secrets. |
| `retryable` | boolean | yes | Whether an immediate retry can succeed. |
| `replyTo` | string | no | Present when the error answers a request. |
| `details` | object | no | Machine-readable context; no secrets. |

#### `state`

Full authoritative snapshot. Broadcast after auth, after every accepted
mutation, and after a change made on the desktop: volume or mute, the main
switch, a bypass, the profiles or the active one, audio starting or stopping,
the output list or the default output. Changes less than 100 ms apart may share
one snapshot. `seq` increases by one per emitted snapshot.

| Field | Type | Required | Notes |
|---|---|---|---|
| `seq` | integer | yes | ≥ 0, monotonic per authenticated session. |
| `volume` | number | yes | 0–100. |
| `mute` | boolean | yes | |
| `neutrafiEnabled` | boolean | yes | The main switch, named Neutrafi: correction, target and EQ are out of the sound while it is false. No profile changes it. |
| `bypassed` | boolean | yes | True only while a hold is active. |
| `processing` | boolean | no | Whether audio runs through the desktop now. While it is false the main switch and a bypass change nothing yet, and the phone shows `effectMessage`, or "Not running" when there is none or `effectState` is `stopped`. Absent on older desktops. |
| `plays` | string | yes | What is in the sound now (1–80 characters): the name of the correction that plays, `EQ only`, `Target only`, `EQ and Target`, `Nothing to change` or `Original sound`. The phone shows it after `On`, `Bypassed` or `Off`, such as `On · Studio room`. |
| `activeProfileId` | string \| absent | no | `null`/absent means no profile. |
| `profiles` | array | yes | At least 0; entries `{id, name, kind, correctionEnabled}`. `kind` is `"speaker"`, `"headphone"` or `"none"`. |
| `output` | object \| absent | no | `{deviceId, name, sampleRateHz, channels}`. Absent means no output/permission. |
| `outputs` | array | no | Up to 32 switchable outputs, same shape as `output`, in desktop Outputs page order with hidden entries left out. Absent on older desktops. |
| `headroomDb` | number | yes | Automatic level change that keeps boosts from clipping, −24…24 dB. Negative means quieter. |
| `survey` | object \| absent | no | `{surveyId, pointIndex, pointCount, role}`: the survey this phone joined, or the live one it may join. |
| `updatedAt` | RFC 3339 string | no | Desktop clock; display only. |
| `effectState` | string \| absent | no | Live-correction state code, 1–32 characters of `a`–`z` and `_`, when the desktop reports one: `not_installed`, `not_set_up`, `ready`, `live`, `refused`, `fault`, `not_loaded`, `unsupported_format`, `no_output` or `stopped`. |
| `effectMessage` | string \| absent | no | Short plain-text state for the phone, such as `Neutrafi is not set up on Speakers.` (1–300 characters). |

A phone MUST render `bypassed` and `neutrafiEnabled` independently. It MUST
show mute and volume independently of the desktop's own volume changes.

#### `position_guidance`

Sent after `survey_join`, after a capture result, and when the operator moves
to another point.

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `pointIndex` | integer | yes | 1-based. |
| `pointCount` | integer | yes | Total points, 1–64. |
| `nextPoint` | object | yes | `{id, label, xM, yM, status, uncertaintyRadiusM?}`. |
| `map` | object | yes | Top-down room map, §8.1. |
| `uncertainty` | object | yes | `{radiusM, improvedPct?}`. |
| `guidance` | object | yes | `{action, directionDeg?, distanceM?, text}`. |
| `level` | object \| absent | no | Live `{dbfs, snrDb, clipping}` if the desktop already has a stream. |

`guidance.action`: `"move"`, `"hold"`, `"wait"` or `"done"`.
`directionDeg`: 0 = up/north on the map, clockwise positive; 0–360.
`text`: short imperative copy, e.g. `"Move 30 cm left"`. The client may show it
verbatim; it must also be usable via the map when text is absent? — `text` is
required in v1.

#### `capture_request`

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `pointId` | string | yes | |
| `durationMs` | integer | yes | 1000–30000. The phone records this long. It includes the sweep, a room tail and a margin for the unknown delay between the phone starting to record and the desktop starting playback. |
| `sampleRateHz` | integer | yes | Exactly `48000` in v1. |
| `channels` | integer | yes | Exactly `1` in v1. |
| `encoding` | string | yes | Exactly `"f32le"` (32-bit little-endian float, −1…+1 nominal). |
| `maxChunkBytes` | integer | yes | 4096–131072; decoded chunk payload cap (base64 must fit the 256 KiB text frame). |
| `outputRoute` | integer array | no | Zero-based desktop output channels carrying the same sweep, each 0–1023. If absent, playback uses channel 0. The desktop validates against the selected device. |

The desktop sends `capture_request` only when it asks for a recording, one at
a time, and never after a join or a `capture_result` on its own. `pointId`
names the request, not just the spot: measuring the same spot again, or
another speaker at it, comes with a new `pointId`. Only the phone that joined
the survey last receives it, with or without `remote_actions`: that phone is
the microphone, and another joined phone can still send `remote_action`. When
the microphone leaves, the phone that joined before it takes over from the next
request. The phone records after a tap, or at once while the desktop's current `remote_view` is `measure` or `apply`: the
desktop sends any pending `remote_view` before the `capture_request`, so the
view the phone holds is the one the request belongs to.

The phone opens its microphone only for a survey that it joined itself on this
connection and has not left. It MUST ignore a `capture_request` for any other
survey, whatever `remote_view` it holds.

The phone SHOULD show a countdown and record with the platform's low-latency
capture path. It MUST NOT clip: if the signal clips, the phone MUST stop and
report `capture_result.accepted: false` style local failure, or wait for
`capture_request` again. A desktop can cancel with `error code:
"capture_rejected"`.

#### `capture_result`

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `pointId` | string | yes | |
| `accepted` | boolean | yes | |
| `reason` | string | no | Present when rejected. |
| `warning` | string | no | Non-fatal quality warning; `accepted` may still be true (for example high clock drift). |
| `metrics` | object | yes | `{snrDb, driftMs, driftPpm?, positionUncertaintyM}`. `driftMs` is the time error accumulated over the capture; `driftPpm` is the estimated clock-rate difference. |
| `uncertainty` | object | yes | `{beforeRadiusM, afterRadiusM, improvedPct}`. |
| `responsePreview` | array | no | Up to 64 `{frequencyHz, splDb}` points for display. |

#### `survey_ended`

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `reason` | `"completed"` \| `"cancelled"` \| `"desktop_ended"` | yes | |

After this the phone stops capture, leaves the survey UI and shows a plain
message. It does not delete already-stored pairing material.

When the desktop finishes, cancels or discards a survey, the server sends
`survey_ended` to every joined phone. It clears each connection's joined state
and open mic stream (as on disconnect), clears the pending `remote_view` and
live position, and stops advertising `survey = 1`.

#### `remote_view`

Since v1.3; only when `remote_actions` is in the session's capabilities.

Sent when the survey step or its data changes, at most 4 per second (coalesced).

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `revision` | integer | yes | Increases with every view change. Actions carry it back. |
| `view` | enum | yes | One of the view ids below. |
| `actions` | array of action ids | yes | Actions the desktop accepts now. The phone shows only these. |
| `data` | object | yes | View-specific, see the table below. |

View ids: `setup_confirm`, `speakers`, `levels`, `area`, `measure`, `results`,
`target`, `strength`, `listen`, `apply`, `done`, `error`.

The desktop writes every user-facing string, so the phone stays a thin
renderer. Every `data` object carries `title` (string) and may carry `body`
(string). Readers ignore fields they do not know. Lengths are in metres on the
phone's schematic room map, which is 6 × 4 m with the left speaker at
(1.1, 0.7) and the right at (4.9, 0.7); `position_update` uses the same map.
The map is a schematic, not to scale: across, the real speakers match the
map's speakers; in depth, a listener `mapDepthM` in front of them lands on the
map's seat at (3.0, 2.9). The desktop takes one speaker spacing, or more when
the measured seat is farther away or a spot behind it would leave the map.
Rings and the dot use the same placement, and stay on the map's edge when
their place is outside it.

| View | Extra `data` fields |
|---|---|
| `setup_confirm` | `rows`: array of `{ label, value, warn? }` (strings, `warn` boolean) |
| `speakers` | `speakers`: array of `{ side: "left" \| "right", state: "waiting" \| "listening" \| "found" \| "failed" }`; `spacingM?` number |
| `levels` | `prompt` string; `meter?` `{ levelDb: number, tone: "good" \| "warn" \| "bad" }` |
| `area` | `choices`: array of `{ area: "seat" \| "sofa", label, description }`; `selected?` area |
| `measure` | `status` string; `spots` `{ captured, min, max }` (integers); `settled` boolean; `rings`: array of `{ xM, yM, radiusM, state: "next" \| "todo" \| "done" }`; `mapDepthM` number, real metres, which the phone does not need |
| `results` | `lines`: array of strings; `spots`: array of `{ pointId, label, excluded }` |
| `target` | `cards`: array of `{ id, name, description, selected }`; `fineTune` `{ bassDb, trebleDb }`; `addons` `{ night, dialogue }` (booleans); `saved`: array of `{ id, name, selected }`, the room's saved targets, empty when it has none |
| `strength` | `choices`: array of `{ strength: "gentle" \| "normal" \| "strong", label, description }`; `selected` strength; `rangeNote?` string |
| `listen` | `side`: `"a"` \| `"b"`; `labels` `{ a, b }`; `blind?` `{ trialId, trial, trials }` (`trial` 1-based) |
| `apply` | `status`: `"saving"` \| `"activating"` \| `"verifying"` \| `"verified"` \| `"marginal"` \| `"failed"` \| `"worse"` |
| `done`, `error` | none beyond `title` and `body` |

#### `mic_stream_request`

Since v1.3; only when `mic_stream` is in the session's capabilities.

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `streamNo` | integer | yes | 1–65535, unique per connection; tags binary frames. |
| `purpose` | `"locate"` \| `"level"` | yes | For the phone UI and logs. |
| `sampleRateHz` | integer | yes | Exactly `48000`. |
| `encoding` | string | yes | Exactly `"f32le"`, mono. |
| `frameSamples` | integer | yes | 480–4800 samples per binary frame (10–100 ms). |
| `maxSeconds` | integer | yes | 1–900. The phone stops by itself after this. |

Only the phone that joined the survey last receives it. It answers with `ack`,
then sends binary frames. It answers `error permission_denied` when the mic
permission is off, and `error survey_not_active`, without opening the
microphone, for a survey that it has not joined itself on this connection or
that it has left.

#### `mic_stream_stop`

Since v1.3; only when `mic_stream` is in the session's capabilities.

Same payload as the client message in §7.1. The desktop also sends it, with
`reason: "no_answer"`, when the phone does not answer a request within 5 s, for
example because the microphone prompt is still open. An answer after that is
ignored, and the phone must not stream.

#### `position_update`

Since v1.3; only when `mic_stream` is in the session's capabilities.

The live dot (C4), at most 10 per second:

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `xM`, `yM` | number | yes | Map units of §8.1. |
| `uncertaintyM` | number | yes | 1-sigma radius. |
| `tracking` | `"ok"` \| `"searching"` \| `"lost"` | yes | |
| `still` | boolean | yes | Desktop's stillness decision (acoustic, or from `motion_state`). |
| `band` | `"a"` \| `"b"` \| `"c"` | no | Locating band in use. |

Positions guide the user only. The desktop never weights or selects captures by
position.

---

## 8. Survey flow

### 8.1 Top-down map units

The map is a right-handed top-down plan in **metres**, origin at the room's
top-left corner, +x right and +y down. `widthM`/`heightM` bound the room.
Speakers are point markers with labels (`L`, `R`, …). The listening seat is a
point. Captured points are markers with a status and an uncertainty radius.

```json
{
  "widthM": 6,
  "heightM": 4,
  "speakers": [{ "id": "spk_l", "label": "L", "xM": 1.1, "yM": 0.7 }],
  "seat": { "xM": 3.0, "yM": 2.9 },
  "points": [
    {
      "id": "pt_003",
      "label": "3",
      "xM": 3.9,
      "yM": 1.55,
      "status": "current",
      "uncertaintyRadiusM": 0.12
    }
  ]
}
```

The phone MUST render this map as the fallback when camera permission is
denied, and SHOULD show it alongside camera guidance. No AR overlay is part of
v1.

### 8.2 Capture sequence

1. Phone sends `survey_join`; desktop `ack`s and sends `position_guidance`.
   No `capture_request` follows the join.
2. Phone moves to `nextPoint`; desktop sends updated `position_guidance` as
   the estimate improves. The phone may show live `level` when available.
3. Desktop sends one `capture_request` when it wants a recording; the phone
   starts a capture of `durationMs` at 48 kHz mono f32 and sends
   `capture_ready`.
4. Desktop acknowledges `capture_ready` and plays the sweep. The phone's
   recording started before playback, so the deconvolved IR is located by peak
   picking, not by the timestamp; the desktop does not need the two clocks to
   agree.
5. Phone sends `capture_upload` chunks in order. Sequence 0 starts the point.
   `final: true` is the last frame and must carry the total sample count.
6. Desktop replies with one `ack` for the **final** upload (or an `error`).
   Per-chunk acks are not required and are discouraged. The `ack` means bytes
   were accepted for decoding, not that the point was accepted acoustically.
7. Desktop sends `capture_result` with the acoustic verdict, drift estimate and
   the updated uncertainty. Nothing else follows until the desktop asks for
   the next recording (step 3).
8. Rejected point: desktop sends `capture_result.accepted: false` with
   `reason`, or an `error`; the phone waits for a new `capture_request`. If
   the desktop stops waiting (cancel or timeout), it sends an `error` with
   `capture_rejected` and `details.pointId`; a later upload for that
   `pointId` is refused.
9. `survey_ended` ends the flow. The phone MUST stop recording immediately.
   Only the desktop ends a survey; captures never end it. A phone may leave its
   part with `survey_leave` (§7.1); the survey stays active on the desktop, its
   pending capture is cancelled and the phone returns to idle.

If the connection drops during capture, the phone MUST stop recording, discard
the partial point by default (privacy and determinism), and show "Desktop
disconnected". A partial upload is not a valid point. A running survey stops
locally, held bypass is cleared on the phone, and controls stay visible but
disabled while offline; any tap while offline does nothing and does not throw.

### 8.3 PCM format and binary frames

JSON `capture_upload` is the required v1 encoding. The decoded PCM is:

* 48 000 Hz;
* mono;
* IEEE-754 binary32, little-endian (`f32le`);
* nominal full scale ±1.0, no dithering required;
* first sample is the first frame of the capture window.

For a JSON upload, `pcmBase64` is the standard RFC 4648 base64 of the decoded
bytes, with padding. `sha256` is over exactly those decoded bytes. The desktop
MUST verify length, `sampleCount * 4 == decoded length`, base64 validity and
hash before accepting.

A binary frame is an optional optimization, negotiated by the server
advertising capability `binary_capture`. When negotiated, a WebSocket **binary**
frame carries:

```text
offset  size  field
0       4     magic "OVC1" (ASCII)
4       4     header length, u32 little-endian = 24
8       8     sequence, u64 little-endian
16      8     capturedAtUnixMs, i64 little-endian
24      var   f32le samples (chunk bytes)
```

The chunk association (`surveyId`, `pointId`, `final`, `sha256`) is carried by
the preceding JSON `capture_upload` with an empty `pcmBase64` and
`"binary": true` extension? — v1 does **not** define a binary metadata message,
so servers MUST NOT advertise `binary_capture` in v1. This section reserves the
framing for a future minor revision; the JSON path is the only interoperable
v1 path today.

### 8.4 Phone-mic caveat

Phone microphones are not reference-grade. The app MUST show the
"Phone mics are not reference-grade" warning before the first capture and
keep the note visible on the position screen. Phone captures may be used for
relative position and quick checks; users who keep a correction should use a
calibrated mic. This is product copy, not a protocol guarantee.

### 8.5 Resuming a survey after a restart

When the desktop restarts during a survey, it keeps a link for the survey
(survey id, layout, sweep and the paired phone's device id). It holds no
tokens. A paired phone that reconnects with its pairing token receives an
optional `resume` object inside `auth_ok`:

| Field | Meaning |
|---|---|
| `surveyId` | Survey the phone was measuring. |
| `pointIndex` | 1-based position the desktop asks for next. |
| `pointCount` | Total positions. |
| `capturedPointIds` | Points already stored; the phone MUST NOT record them again. A desktop-led survey leaves it empty: the desktop chooses what to record. |
| `active` | `true` when the desktop has the survey loaded, so `survey_join` succeeds now. |

The field is additive. Phones that ignore it keep working, and desktops omit it
when there is nothing to resume. On resume the desktop reloads the recordings
stored for the linked draft, maps them to the phone positions and reports the
restored positions in `capturedPointIds`. While a survey is resumed, `survey_join` is
accepted only from a phone that was paired to it; other phones receive
`permission_denied` with the reason. Links expire 30 days after their last
change, and a link is refused when the desktop certificate pin has changed.

### 8.6 Mic stream binary frames (v1.3)

Binary frames are allowed only for an open stream. Layout, little-endian:

```text
offset  size  field
0       4     magic "OVS1" (ASCII)
4       4     header length, u32 = 32
8       4     streamNo, u32
12      4     flags, u32 (bit 0: final frame; other bits 0)
16      8     firstSample, u64: index of the first sample since the stream began
24      8     capturedAtUnixMs, i64: phone clock, diagnostics only
32      var   f32le samples, frameSamples * 4 bytes (the final frame may be shorter)
```

- `firstSample` of each frame equals the previous frame's `firstSample` plus
  its sample count. A jump means the phone dropped audio. The desktop marks a
  gap and resets tracking. It never stretches audio across a gap.
- The phone MUST NOT drop audio silently. If its send buffer exceeds 2 s, it
  drops the oldest whole frames, so the next frame shows a jump.
- The desktop ignores audio past `maxSeconds`, and audio more than 2 s ahead of
  the time since its request. When nothing else comes, the 2 s frame gap limit
  (§11.3) ends the stream.
- No per-frame hash: TLS already protects integrity.
- The desktop never uses `capturedAtUnixMs` for timing. Timing comes from the
  audio itself (clicks, sample counts), as for sweeps.
- `OVC1` (§8.3) stays reserved and unused.

Sweep captures keep using `capture_request` / `capture_upload`.

---

## 9. Command semantics

| Command | Applies to | State effect | Never does |
|---|---|---|---|
| `set_volume` | master volume | `volume` | Change mute, main switch, profile |
| `set_mute` | master mute | `mute` | Change volume or main switch |
| `set_neutrafi` | main switch | `neutrafiEnabled` | Release an active bypass |
| `bypass_hold` | momentary A/B | `bypassed = true` only while held | Set `neutrafiEnabled = false` |
| `bypass_release` | momentary A/B | restores the sound from before the hold | Turn on a main switch that was off |
| `switch_profile` | active profile | profile + side effects in one snapshot | Partially apply a profile |
| `switch_output` | default output | output + profile binding side effects in one snapshot | Change the set of outputs |
| `phone_log` | desktop log folder | none; the desktop saves a `phone.log.<day>` file | Change control state or the survey |
| `survey_join` | survey | `survey` in state | Start capture without `capture_request` |
| `capture_ready` | survey point | desktop starts sweep playback | Change control state |
| `capture_upload` | survey point | no control state | Upload desktop audio |

Commands are idempotent where possible. The desktop applies accepted commands
atomically and publishes one `state` with the resulting values. A command that
races another is ordered by the desktop; the later `state.seq` wins. The phone
MUST NOT optimistically show a value as confirmed until it sees a `state` with
that value or an `ack` for a command whose effect is displayed as pending.

---

## 10. Errors

Error codes:

| Code | Retryable | Meaning |
|---|---|---|
| `unsupported_version` | no | Protocol major mismatch. |
| `not_authenticated` | no* | `auth` required or session expired. Re-handshake once with the pairing token. |
| `pairing_invalid` | no | Wrong code/token, burned, or forgotten. |
| `pairing_expired` | no | Pairing window ended, or nobody answered the question of §6.1 in time; regenerate on desktop. |
| `rate_limited` | yes | Back off; honor `details.retryAfterMs` if present. |
| `unknown_message` | no | Unknown `type`. |
| `invalid_argument` | no | Bad field/range/enum or malformed payload. |
| `not_available` | yes | Valid request the desktop cannot satisfy now (no output, hold active, survey busy, another phone waiting to be allowed). |
| `permission_denied` | no | Desktop denied the capability/user action. |
| `survey_not_active` | yes | No survey to join or it ended. |
| `capture_rejected` | yes | Desktop refused the capture; see `message`. |
| `message_too_large` | no | Frame or upload exceeds limits. |
| `internal` | yes | Unexpected desktop failure; log a correlation id, never secrets. |
| `stale_view` | yes | `remote_action.revision` is older than the current `remote_view`, or the same action just ran on it; the phone redraws from the next `remote_view` (v1.3). |

`*` A client may retry once after `not_authenticated` by re-running `auth`
with its stored pairing token; otherwise it must re-pair.

Error messages are user-safe. They never include tokens, certificate bytes,
file paths or PCM. `details` may include `retryAfterMs`, `field`, `surveyId` or
`pointId`.

---

## 11. Limits and rate limits

### 11.1 Message limits

| Limit | Value |
|---|---|
| WebSocket text message | 256 KiB |
| WebSocket binary frame | 256 KiB |
| `capture_upload` decoded bytes | `min(maxChunkBytes, 128 KiB)` |
| Capture duration | 30 s, and at most 1 % more than `durationMs` asks for |
| Captures uploading at once per connection | 1; a chunk for another point drops the first |
| Open connections | 16 per source address, 64 in total; the desktop closes any more at once |
| Points per survey | 64 |
| `clientName` | 64 chars |
| Token length | 16–512 chars |
| JSON nesting | 128 |
| Open mic streams per connection | 1 |
| Mic stream data rate | 192 kB/s (48 kHz × 4 bytes) |

A text frame over 256 KiB gets `message_too_large` and MAY be followed by a
close. A capture chunk over `maxChunkBytes` (or one whose base64 envelope would
exceed 256 KiB) gets `invalid_argument` and the point is rejected.

### 11.2 Rate limits (per connection unless stated)

| Operation | Limit |
|---|---|
| Control commands | 20/s, burst 40 |
| `state` events emitted | one for each accepted command that changes something; changes on the desktop together, at most 10/s |
| `hello` | 3/min per source address, counted since its last successful `auth` |
| `auth` attempts | 5/min per source address, counted since its last successful `auth`; 5 per pairing session |
| New pairing sessions | 10/hour per desktop |
| `capture_upload` | 32 chunks/s; chunks ≤ 128 KiB decoded |
| `survey_join` | 3/min |
| `remote_view` events | 4/s (coalesced) |
| `position_update` events | 10/s |
| `motion_state` events | 10/s |
| `remote_action` | counts as a control command |

Exceeding a limit yields `rate_limited` with `details.retryAfterMs`; repeated
abuse MAY close with WebSocket code `1013` (Try Again Later).

A phone paces a volume drag below the command limit and always sends its last
value. Reconnecting has no limit of its own, so a phone on weak Wi-Fi can always
come back; `hello`, `auth` and the open connections (§11.1) are limited.

### 11.3 Timeouts

| Step | Timeout |
|---|---|
| TLS handshake and WebSocket request together | 10 s |
| Signing in after that | 10 s, or the desktop closes the connection. For a typed code, up to `pairing_nonce` |
| Sending one frame to a phone that does not read | 30 s, then the desktop closes the connection |
| `hello_ack` | 10 s |
| `auth_ok` | 10 s |
| `pairing_commitment` and `pairing_reveal` | 10 s each |
| Question whether to allow a phone (§6.1) | 60 s from `pairing_nonce`, then the desktop ends it with `pairing_expired` and closes the connection |
| Idle keepalive (WebSocket ping) | 10 s interval; close after 30 s with no inbound frame (either direction for client ping/pong) |
| Automatic reconnect delays | 1, 2, 5, 10 s, then every 20 s; immediate on foreground or Reconnect |
| Capture, from `capture_request` to its last chunk | 60 s, then the desktop cancels it with `capture_rejected` |
| Pairing window | 120 s |
| Session token | 600 s (renewable by pairing token) |
| Mic stream answer | 5 s (desktop stops the stream with `reason: "no_answer"`) |
| Mic stream frame gap | 2 s (desktop stops the stream with `reason: "timeout"`) |

---

## 12. Security considerations

### 12.1 Threat model

| Threat | Mitigation |
|---|---|
| Someone on the LAN scans for the service | mDNS only while Remote is on; pairing required; auth attempts limited. |
| Passive Wi-Fi eavesdropper | TLS 1.2+ (TLS 1.3 preferred), no plaintext mode. |
| Active MITM while pairing with the QR code | The pin in the code comes from the desktop's screen; a different certificate is fatal. |
| Active MITM while pairing with the typed code | mDNS can hold the pin of the attacker, so the pin alone does not help. Both screens show the check number of §6.1, which differs when the certificates differ; the pairing needs a yes on both sides. |
| Active MITM after pairing | The saved pin; a different certificate is fatal. |
| Guessing the 6-digit code | 20-bit code + 120 s window + 5 attempts + per-source rate limit + session invalidation; a right guess only raises the question on the desktop. |
| Replay of a QR token | One-time token, burned on success, short window. |
| Stolen phone | Tokens in Keychain/Keystore; desktop can Forget; session tokens expire. |
| Malicious client sends huge/odd JSON | Size limits, schema validation, unknown-field tolerance, rate limits. |
| Desktop compromised / cert changed | Pin mismatch; require explicit re-pair. |
| Cross-origin browser attack | Not a browser API; server rejects `Origin` headers and non-`wss` schemes. |
| Data exfiltration | LAN only; no cloud endpoints; no telemetry; captures never leave the LAN. |

### 12.2 TLS and pinning

* The desktop generates a self-signed ECDSA P-256 (or RSA-3072) key pair on
  first run, stores the private key in its data folder in a file only the user
  can read, and exposes only the SHA-256 of the DER leaf certificate in `fp`
  and the QR. Only the QR proves that the hash is the desktop's; `fp` in mDNS
  is a claim that the check number confirms (§6.1).
* The phone computes SHA-256 over the **DER-encoded leaf certificate** and
  compares in constant time to the pinned hex.
* After pairing, the phone trusts the certificate through the pin alone. It
  checks neither the chain, the validity dates nor the host name: a certificate
  with the pinned hash is the desktop's own, at any address. IP SANs are
  included for the advertised addresses.
* TLS 1.2 is the floor; TLS 1.3 is preferred. Weak ciphers are disabled.
* The certificate is rotated only with an explicit **Re-pair** flow on the
  desktop. When the pin does not match, the phone sends no token, stops trying
  and offers to pair again. It keeps the saved pairing until then, because any
  host at the saved address can present another certificate.

### 12.3 No connection without a pin

The phone always has a pin before it connects: from the QR code, from mDNS, or
typed from the desktop's screen, which shows the fingerprint next to the address
for a user who cannot scan on a network that blocks mDNS. A pin from mDNS only
says which certificate to expect. The phone stores it after the check number
showed that it is the desktop's (§6.1). A different certificate later is a hard
failure with a **Re-pair** action.

### 12.4 Pairing-code handling

Codes are displayed only on the desktop, never logged, and entered only on the
phone. Compare them in constant time; erase them when the window closes. The
desktop invalidates a code after one success, five failures, or 120 s.

A right code does not pair a phone. It raises one question on the desktop, and
only "Allow" there and "Yes" on the phone give a token (§6.1). The check depends
on the two users: whoever presses "Allow" without comparing the numbers may
allow a device in between. The check number and the nonces are never logged.

### 12.5 Privacy

* **LAN only.** The app opens no internet connection for control, discovery or
  capture. There is no cloud relay, account, analytics, crash upload or
  telemetry.
* **No desktop audio on the phone.** The phone receives control state and
  survey guidance; it never receives the desktop's playback stream.
* **Capture stays on the LAN.** PCM goes phone → desktop only and is used for
  the survey. Captures are not uploaded; the app must state this in the survey
  UI. The raw phone audio is not stored. The desktop deconvolves the capture
  to an impulse response, which is always saved as a WAV file with a JSON file
  beside it. Recordings older than 30 days are removed at start; the user can
  clear them in Settings, Privacy. There is no retention setting.
* **Minimal logs.** No tokens, codes, PCM, or full IP addresses in user-facing
  logs. Diagnostics are opt-in and local.
* **Forget.** Forgetting removes the pairing token on both devices and the
  saved pin; the desktop label is deleted. The phone sends `forget_device`
  while connected, and clears its own copy if it cannot reach the desktop.

### 12.6 Out of scope

The protocol does not defend against a compromised desktop or phone OS, a
malicious local router, or someone with physical access to an unlocked phone.
It is not designed for WAN use, NAT traversal, multi-user accounts, or
remote support.

---

## 13. Reference implementation notes

* Server state is authoritative; the phone is a thin client.
* The mobile app's `src/protocol/` mirrors the schema. The mock server in
  `src/protocol/mockServer.ts` covers volume, profiles, output switching and a
  simple survey without a desktop. The step-by-step remote-view measurement
  needs a real desktop.
* Rust types live in `rust/crates/nf-remote-proto` under
  `MIT OR Apache-2.0`; the desktop may use them without affecting the phone's
  licence.
* Fixtures in
  [`examples/`](https://github.com/neutrafi/neutrafi/tree/main/docs/protocol/examples)
  are the interoperability tests. Both the Rust crate and the mobile Jest suite read the same files.

## 14. Change log

| Version | Date | Change |
|---|---|---|
| 1 | 2026-11-18 | Initial public v1: discovery, pairing, control, survey capture. |
| 1.1 | 2026-11-19 | Additive: `capture_ready` client message, optional `capture_result.warning` and `capture_metrics.driftPpm`. No wire-major change; readers already ignore unknown fields. |
| 1.2 | 2026-11-20 | Additive: optional `auth_ok.resume` hint (§8.5) for resuming a survey after a desktop restart. |
| 1.3 | 2026-12-09 | Additive: capabilities `remote_actions`, `mic_stream`, `motion`; messages `remote_view`, `remote_action`, `mic_stream_request`, `mic_stream_stop`, `position_update`, `motion_state`; binary `OVS1` frames (§8.6); error `stale_view`; readers ignore unknown capability names (§5.3). |
| 1.3 | 2026-12-10 | Timing only, no field change: the desktop leads. `capture_request` is sent once per desktop request and never after `survey_join` or `capture_result`; `pointId` is unique per request; a pending `remote_view` is sent first; a cancelled request is answered with `capture_rejected` (§7.2, §8.2). |
| 1.4 | 2026-12-17 | Additive: client message `forget_device` with empty payload so Forget removes the pairing on both sides; desktop forgetting drops sessions and closes the device's connection, and a forgotten `pairing_token` is refused with `pairing_invalid` (§4.4, §7.1). |
| 1.4 | 2026-12-17 | Additive: client message `survey_leave` with empty payload so the phone leaves the survey without closing its connection; the desktop ends the mic stream and cancels a pending capture (§7.1, §8.2). |
| 1.4 | 2026-12-17 | Keepalive and reconnect: desktop pings every 10 s and closes after 30 s without inbound frames; phone shows Offline/Connecting and reconnects at 1, 2, 5, 10, then 20 s, clearing only on explicit token refusal (§6, §8.2, §11.3). |
| 1.5 | 2026-12-17 | Additive: optional `state.outputs` list (at most 32 entries), capability `switch_output`, and client message `switch_output` to switch the desktop default output on the same path as its Outputs page. No wire-major change; older peers ignore it (§7.1, §7.2). |
| 1.6 | 2026-12-19 | Additive: capability `phone_log` and client message `phone_log`, carrying the phone's redacted event log (at most 131072 bytes). The desktop redacts it again and saves it as `phone.log.<day>` in its log folder (§7.1, §7.2). No wire-major change; older peers answer `unknown_message` and the phone never sends it. |
| 1.7 | 2026-12-22 | Additive: optional `state.processing`, whether audio runs through the desktop, and optional `state.effectState` and `state.effectMessage`, the state of the Windows live correction and its text (§7.1). `state.survey` also names the live survey a phone may join before it joins, and a `state` follows every desktop-side change of the main switch, a bypass, the profile and the audio (§7.2). No wire-major change; older peers ignore the fields. |
| 1.8 | 2026-12-22 | The main switch is named Neutrafi: `state.correctionEnabled` is now `state.neutrafiEnabled` and `set_correction` is now `set_neutrafi`. Nothing used the old names outside this repository, so there is no alias. New: required `state.plays`, the words for what is in the sound now (§7.1, §7.2). |
| 1.8 | 2026-12-24 | Behaviour only, no field change: a phone that signs in again replaces its older connection (§6), `capture_request` and `mic_stream_request` go to the phone that joined last (§7.2), and a double tap runs a `remote_action` once (§7.1). |
| 1.8 | 2026-12-24 | Additive: `mapDepthM` in the data of the `measure` view, so that the rings and the live dot stay on the map when the seat is far from the speakers (§7.2). Phones need no change. |
| 1.9 | 2026-12-24 | Pairing with the typed code shows a check number on both screens and needs a yes on both. New messages `pairing_commitment`, `pairing_nonce`, `pairing_reveal` and `pairing_confirm`; a right code is no longer answered with `auth_ok` (§6.1). §3.3, §4.3 and §12 no longer say that the pin from mDNS stops a device in the middle. A phone opens its microphone only for a survey that it joined itself (§7.2). Nothing is released, so there is no way back to the old flow. |
