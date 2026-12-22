# Neutrafi Control IPC v1

**Status:** draft v1, 2026-12-16. **Protocol name:** `neutrafi.control-ipc`.
**Wire version:** `1`. **Transport:** local Unix domain socket or Windows named pipe.

This is the local control channel between the `neutrafi` command-line tool
(the desktop app's own program) and the running desktop app. It is separate
from the plugin endpoint in [PLUGIN_IPC.md](PLUGIN_IPC.md). The plugin
endpoint and its protocol do not change and gain no new rights.

---

## 1. Scope and security

* **No network sockets.** macOS and Linux use a Unix domain socket. Windows
  uses a local named pipe and rejects remote clients with
  `PIPE_REJECT_REMOTE_CLIENTS`. Framing and messages are identical on every
  platform; only the transport differs.
* **Local user only.** The endpoint reuses the plugin socket's transport
  rules: a Unix socket with mode `0600` in a `0700` parent folder, an existing
  live socket is never taken over, a stale socket left by a crash is removed
  before binding, and a lock file makes a simultaneous bind race-safe. A
  non-socket path is never replaced. Windows grants access only to the
  current process user SID (`D:P(A;;GA;;;<SID>)`) and requires the first pipe
  instance, so only one copy can own the endpoint.
* **No credentials.** Filesystem permissions or the Windows pipe DACL are the
  authentication boundary. The endpoint is reachable only by the same user.
* **Bounded input.** Every request line is capped at **8192 bytes** including
  the newline. Larger lines receive `message_too_large` and the connection
  closes. Unknown fields are ignored for forward compatibility, but every
  request id, action name, query name and parameter is validated before it
  reaches the desktop.

### Socket locations

| Platform | Path | Notes |
|---|---|---|
| macOS | `~/Library/Application Support/com.neutrafi.eq/run/control-ipc.sock` | Tauri `app_data_dir()` + `run/control-ipc.sock` |
| Linux | `$XDG_RUNTIME_DIR/com.neutrafi.eq/control-ipc.sock`; without `XDG_RUNTIME_DIR`, `$XDG_DATA_HOME/com.neutrafi.eq/run/control-ipc.sock`, else `~/.local/share/com.neutrafi.eq/run/control-ipc.sock` | Relative XDG values are ignored. Directory `0700`, socket `0600` |
| Windows | `\\.\pipe\neutrafi-control-ipc-<hash>` | FNV-1a 64-bit hash of the current Windows username encoded as UTF-16LE |

Both sides honour `NEUTRAFI_CONTROL_IPC` as an endpoint override. On Windows
it must use the local `\\.\pipe\` namespace. The override is intended for
tests and local development, not production configuration.

---

## 2. Framing

* UTF-8 **JSON Lines**: one JSON object per line, `\n` terminated.
* A request line is capped at **8192 bytes**. Oversized input receives a
  `message_too_large` error and the connection closes.
* A reply can be longer: the Profile list grows with the number of Profiles.
  Clients should accept replies up to **4 MiB**.
* Unknown fields are ignored. A breaking change bumps the version; clients
  must not guess or downgrade.
* Every message has a `type` discriminator. The client sends `hello` first.

---

## 3. Handshake

```json
{"type":"hello","version":1}
```

The server replies:

```json
{"type":"hello","version":1,"protocol":"neutrafi.control-ipc"}
```

`version` must equal `1` and `protocol` must equal `neutrafi.control-ipc`.
A mismatch receives `version_unsupported`; any message before `hello`
receives `hello_required`. In both cases the server closes the connection.

---

## 4. Requests and replies

Every query or action carries a non-empty `id` string of 1 to 128 bytes
without control characters. The reply echoes the same `id`. Replies are
uniform:

```json
{"type":"result","id":"1","ok":true,"data":null}
```

A failure is an error object with `code` and `message`:

```json
{"type":"error","id":"1","code":"outputs.device_not_found","message":"That output is not connected."}
```

Errors detected before a request id is known (for example handshake errors)
omit `id`.

### Queries

```json
{"type":"query","id":"1","query":"status"}
```

| Query | `data` shape |
|---|---|
| `status` | `{ "version": string, "output": { "id": string, "name": string } \| null, "volume": { "level": number (0..1), "percent": number (0..100), "path": string }, "mute": boolean, "outputsError": string \| null, "neutrafi": { "enabled": boolean, "bypassed": boolean, "status": string }, "activeProfile": { "id": string, "name": string } \| null, "engine": { "running": boolean, "sampleRate": number, "bufferFrames": number, "starting": boolean, "startError": string \| null, "message": string } }`. When the outputs cannot be read, `outputsError` says why and `output`, `volume` and `mute` are `null`. `neutrafi` is the main switch; its `status` is the text that every view shows, such as `On · Studio room` |
| `output.list` | `{ "activeId": string \| null, "outputs": [{ "id": string, "name": string, "active": boolean }] }` — connected output devices in backend listing order |
| `profile.list` | `{ "profiles": [{ "id": string, "name": string, "kind": string, "meta": string }], "activeId": string \| null }` |
| `app.list` | `{ "apps": [{ "id": string, "name": string, "level": number (0..maxLevel), "muted": boolean, "status": string }], "perAppVolume": boolean, "perAppMute": boolean, "detail": string \| null }` |

### Actions

```json
{"type":"action","id":"2","action":{"name":"output.next"}}
```

Action parameters sit beside `name` in the `action` object. Each action has a
stable id used by the CLI and by system-wide shortcuts.

| Action id | Parameters | Result `data` |
|---|---|---|
| `output.set` | `target`: output name or id | `{ "output": { "id", "name" } \| null }` |
| `output.next` | none | same |
| `output.previous` | none | same |
| `output.switch_pair` | none | same; error `outputs.compare_pair_size` when the Compare pair has fewer than two routes |
| `volume.set` | `percent`: 0–100 | `VolumeChange`: `{ "level": 0..1, "muted": boolean, "path": string, "deviceName": string \| null }` |
| `volume.up` | optional `step`: 1–100 (default 2) | same |
| `volume.down` | optional `step`: 1–100 (default 2) | same |
| `mute.on` | none | same |
| `mute.off` | none | same |
| `mute.toggle` | none | same |
| `neutrafi.on` | none | `{ "enabled": boolean, "bypassed": boolean, "status": string, "running": boolean }`; `running` says whether system audio passes through Neutrafi |
| `neutrafi.off` | none | same |
| `neutrafi.toggle` | none | same |
| `profile.use` | `target`: Profile name or id | `{ "profile": { "id", "name" } }` |
| `app.volume` | `app`: app name or identifier, `percent`: 0–200 (clamped to the platform maximum) | `{ "app": { "id", "name", "level", "muted" }, "note": string \| null }`; `note` says why the saved change is not heard now |
| `app.mute.on` | `app`: app name or identifier | same |
| `app.mute.off` | `app`: app name or identifier | same |
| `app.mute.toggle` | `app`: app name or identifier | same |
| `window.show` | none | `null` |
| `app.quit` | none | `{"quit": true}` after the survey confirmation; error `cancelled` if the person keeps the app open |

A target name resolves as: exact id first, then a case-insensitive exact
name, then a unique case-insensitive part of a name. An ambiguous target is
an error that lists every match. App identifiers are 1 to 256 characters with
no control characters and no space at either end, such as `spotify.exe`,
`firefox` or `Some App.exe`. `app.list` and `app.volume`/`app.mute.*` include
playing apps even without a saved level; a hidden app is still reachable by its
exact identifier. The platform maximum is 200 percent on macOS, 150 on Linux and
100 on Windows; on Linux the system mixer applies a boost above 100 percent itself,
without Neutrafi's limiter. Changes outside the app emit `apps://changed`. `output.next` and `output.previous` walk the
connected outputs in backend listing order and wrap around. `window.show`
shows and focuses the main window. `app.quit` uses the same quit path as the
tray, including the survey confirmation dialog when a survey is running. The
control reply comes after the person has answered, just before the app exits.

The actions call the same shared desktop functions as the matching Tauri
commands. Output switches emit the existing device and profile events; volume
and mute changes emit `volume://changed` and poke the volume display;
changes of the switch emit `correction://changed`; Profile activation emits
`correction://changed` and `profile://changed` and refreshes the tray.

`neutrafi.on` and `neutrafi.off` set the main switch, named Neutrafi. Off takes
the correction, the target and the EQ out of the sound. `profile.use` never
changes the switch.

Where Neutrafi can process system audio, `neutrafi.on` also starts it when it is
idle, as the tray item does. A refused start replies with `audio.start`.

---

## 5. Errors

| Code | Meaning |
|---|---|
| `hello_required` | A message other than `hello` arrived first. |
| `version_unsupported` | The `hello` version is not supported. |
| `invalid_message` | The line is not valid JSON, is missing a required field, or has an unknown `type`, query or action shape. |
| `invalid_params` | A known action has invalid parameter values (empty or overlong target, volume outside 0–100, app level outside 0–200, step outside 1–100). |
| `message_too_large` | The line exceeded 8192 bytes. |

Action failures pass through the desktop command error code and message,
such as `name.not_found`, `name.ambiguous`, `outputs.device_not_found`,
`apps.per_app_unsupported`, `profile.not_found` or `correction.invalid`. On
platforms without per-app audio, `app.volume` and `app.mute.*` return the
same `apps.per_app_unsupported` error as the UI.

---

## 6. Client and single-instance behaviour

* The CLI parses arguments before Tauri or GTK starts, so offline `tools`
  commands and `status` do not need a display. It connects, sends `hello`,
  sends one query or action with id `1`, and exits.
* `status` and `quit` never start the app. With no endpoint, `status` reports
  that Neutrafi is not running and exits `3`; `quit` fails with the same
  message and exit code.
* Every other CLI command starts the app hidden in the tray when no endpoint
  answers (`--hidden`), waits up to about 10 seconds for the socket, then
  sends the request. On Linux the child starts in its own session with null
  stdio. On macOS, a binary inside an `.app` bundle starts through
  `/usr/bin/open -g <bundle> --args --hidden` so audio permissions belong to
  the app, not the terminal. On Windows the child starts detached.
* Starting the app while another copy runs asks the running copy, through
  this socket with `window.show`, to show its window and exits with code `0`.
  A simultaneous start of two copies is settled by the endpoint lock: exactly
  one copy serves the socket and won, and the other asks the winner to show
  its window (unless it was a hidden tray start) and exits.
* Release Windows builds use the GUI subsystem. CLI invocations attach to the
  parent console only when standard handles are missing, so output appears in
  cmd and PowerShell and redirected output and pipes keep working.

---

## 7. Examples

```jsonl
{"type":"hello","version":1}
{"type":"hello","version":1,"protocol":"neutrafi.control-ipc"}
{"type":"action","id":"1","action":{"name":"volume.up","step":5}}
{"type":"result","id":"1","ok":true,"data":{"level":0.55,"muted":false,"path":"software","deviceName":"Desk Speakers"}}
{"type":"query","id":"2","query":"status"}
{"type":"result","id":"2","ok":true,"data":{"version":"0.1.0","output":{"id":"usb-dac","name":"Desk DAC"},"volume":{"level":0.55,"percent":55,"path":"software"},"mute":false,"neutrafi":{"enabled":true,"bypassed":false,"status":"On · Studio room"},"activeProfile":{"id":"studio-room","name":"Studio room"},"engine":{"running":true,"sampleRate":48000.0,"bufferFrames":512,"message":"System audio is routed through Neutrafi."}}}
```

## 8. Compatibility and privacy

* The protocol is local-only. It performs no telemetry and opens no network
  connection.
* Adding a field or a new action id is backward compatible. Removing a field
  or changing an existing meaning is a breaking change and bumps the version.
* This endpoint never carries audio, credentials, tokens or secrets. Audio
  stays in the desktop process.
