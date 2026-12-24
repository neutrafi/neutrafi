# Neutrafi Plugin IPC v1

**Status:** draft v1, 2026-11-19. **Protocol name:** `neutrafi.plugin-ipc`.
**Wire version:** `1`. **Transport:** local Unix domain socket or Windows named pipe.

This protocol is the local control channel between the Neutrafi desktop app
(AGPL-3.0) and the Neutrafi Monitor Correction plugin. It exists so the
plugin's double-correction banner can offer a working **Disable systemwide**
action instead of instruction-only text.

It is deliberately tiny: status and one action. It never carries audio, profile
files, measurement data, plugin state, or commands that enable processing.

---

## 1. Scope and security

* **No network sockets.** macOS and Linux use a Unix domain socket: on Linux
  under `$XDG_RUNTIME_DIR` when it is set, otherwise in the desktop app's data
  directory. Windows uses a local named pipe and rejects remote clients with
  `PIPE_REJECT_REMOTE_CLIENTS`. Framing and messages are identical on every
  platform; only the transport differs.
* **Local user only.** The socket is created with mode `0600`; its parent
  directory (`run`, or `com.neutrafi.eq` under `$XDG_RUNTIME_DIR`) is mode
  `0700`. Before binding, the server probes an existing socket: one that
  refuses connections was left by a crashed process and is unlinked; one that
  accepts belongs to a running instance, and the new server refuses to start
  rather than take it over. It never replaces a non-socket file. Windows grants
  access only to the current process user SID, which is also named as the owner
  (security descriptor `O:<SID>D:P(A;;GA;;;<SID>)`), and requires the first pipe instance, refusing to attach to an existing
  endpoint. A pipe disappears with its server process, so Windows has no stale
  endpoint to clean up. The client also checks that the current user owns the
  pipe before it trusts it.
* **No credentials.** Filesystem permissions or the Windows pipe DACL are the
  authentication boundary. The endpoint is reachable only by the same user.
* **No silent bypass.** `disable_systemwide_correction` turns the desktop's
  main switch, named Neutrafi, off. It never enables the plugin or bypasses the plugin;
  the plugin stays in the signal path.

### Socket locations

| Platform | Path | Notes |
|---|---|---|
| macOS | `~/Library/Application Support/com.neutrafi.eq/run/plugin-ipc.sock` | Tauri `app_data_dir()` + `run/plugin-ipc.sock` |
| Linux | `$XDG_RUNTIME_DIR/com.neutrafi.eq/plugin-ipc.sock`; without `XDG_RUNTIME_DIR`, `$XDG_DATA_HOME/com.neutrafi.eq/run/plugin-ipc.sock`, else `~/.local/share/com.neutrafi.eq/run/plugin-ipc.sock` | runtime dir is the per-user socket location; the fallback is Tauri `app_data_dir()` + `run/plugin-ipc.sock`. Relative XDG values are ignored. Directory `0700`, socket `0600` |
| Windows | `\\.\pipe\neutrafi-plugin-ipc-<hash>` | FNV-1a 64-bit hash of the current Windows username encoded as UTF-16LE |

Both sides honour `NEUTRAFI_PLUGIN_IPC` as an endpoint override. On Windows
it must use the local `\\.\pipe\` namespace. This is intended for tests and
local development, not production configuration.

---

## 2. Framing

* UTF-8 **JSON Lines**: one JSON object per line, `\n` terminated.
* A line is capped at **8192 bytes**. Larger lines receive a
  `message_too_large` error and the connection closes.
* Unknown fields are ignored, so adding optional fields is backward compatible.
* A breaking change bumps the version; clients must not guess or downgrade.

Every message has a `type` discriminator. Both sides send `hello` first.

---

## 3. Handshake

```json
{"type":"hello","version":1}
```

The server replies:

```json
{"type":"hello","version":1,"protocol":"neutrafi.plugin-ipc"}
```

`version` must equal `1` and `protocol` must equal `neutrafi.plugin-ipc`.
A mismatch receives `version_unsupported`; any message before `hello` receives
`hello_required`. In both cases the server closes the connection.

---

## 4. Messages

### `status`

Request the current desktop status.

```json
{"type":"status"}
```

Reply:

```json
{
  "type": "status",
  "systemwideCorrectionActive": true,
  "activeProfileId": "studio-room"
}
```

| Field | Type | Meaning |
|---|---|---|
| `systemwideCorrectionActive` | boolean | The desktop plays a correction now: system audio runs, the Neutrafi switch is on, no A/B hold is active, the store has an active profile, and the correction in use has at least one filter. A flat profile with only an EQ reports `false`. |
| `activeProfileId` | string \| null | The active profile id, or `null` when none is selected. |

The plugin treats this as authoritative while connected. The desktop never
writes a `systemwide` flag into `active.json`, which holds only the active
profile id and the Target of the output that plays. The plugin still parses an optional `systemwide` field from older
or hand-written pointers as its disconnected fallback, documented in
`rust/crates/nf-plugin/src/profile.rs`.

### `subscribe`

Ask for `status` now and whenever it changes.

```json
{"type":"subscribe"}
```

The server sends an immediate `status` line, then pushes another `status` when
the recomputed status differs, for example when system audio starts or stops.
The desktop polls its audio path, live stage and profile store every 250 ms;
the plugin also sends a `status` request every few seconds as a keep-alive.
Subscription is per connection and disappears on disconnect.

### `disable_systemwide_correction`

Perform exactly the action of turning the main switch of the desktop app,
named Neutrafi, off.

```json
{"type":"disable_systemwide_correction"}
```

Success reply:

```json
{
  "type": "disable_systemwide_correction",
  "ok": true,
  "systemwideCorrectionActive": false,
  "activeProfileId": "studio-room"
}
```

The correction, the target and the EQ keep their settings and are out of the
sound. The action also releases any A/B bypass, and emits the existing
`correction://changed` Tauri event so the UI re-renders. On failure the reply
is an `error` with code `disable_failed` and the switch keeps its state.

### `error`

```json
{"type":"error","code":"version_unsupported","message":"desktop speaks plugin IPC v1; client sent v2"}
```

| Code | Meaning |
|---|---|
| `hello_required` | A message other than `hello` arrived first. |
| `version_unsupported` | The `hello` version is not supported. |
| `invalid_message` | The line is not valid JSON or has no known `type`. |
| `message_too_large` | The line exceeded 8192 bytes. |
| `disable_failed` | The desktop app could not turn Neutrafi off. |

---

## 5. Client behaviour (plugin)

* Runs on a dedicated background thread named `nf-plugin-ipc`, which starts
  when the editor of an instance opens for the first time. The GUI thread
  only reads a snapshot behind a short mutex; the audio thread never touches
  this module.
* Connects to the socket (Windows: the pipe, opened nonblocking), sends
  `hello`, `status` and `subscribe`, then reads with a short timeout so a
  **Disable systemwide** click is handled promptly. Removing the instance ends
  a waiting read at once.
* When the connection closes (for example the desktop quit), the client drops
  the desktop status at once and reconnects with exponential backoff from
  250 ms to 4 s, so a restarted desktop is picked up without reopening the
  editor. A missing socket or pipe, a busy pipe and a refused connection are
  all handled the same way. The last error is kept for diagnostics.
* **Fails open.** The audio thread never waits on the endpoint. Without a
  desktop the plugin keeps processing with its own parameters; only the
  banner falls back.
* While connected, `systemwideCorrectionActive` replaces the file-polling
  heuristic for the warning banner. While disconnected, the banner keeps the
  current instruction-only copy and never claims it disabled anything.
* The editor's **Disable systemwide** banner action is live only while
  connected. The help window explains the connected and disconnected cases.

## 6. Server behaviour (desktop)

* A single accept loop spawns one thread per connection. No network listener,
  no port, no mDNS. On Windows the loop keeps one unconnected pipe instance
  listening and creates the next instance before it serves a connected one.
* Handler state is plain `Arc<Mutex<CorrectionControl>>` plus `ProfileStore`,
  so handler tests run with a temporary socket and no GUI.
* Every `disable_systemwide_correction` invokes
  `CorrectionControl::set_enabled(false)`, which is the same state change as
  the UI switch, then publishes the event to the Tauri app.
* The UI listens for `correction://changed` and reads its correction snapshot
  again.

## 7. Examples

Complete line-by-line examples live in `docs/protocol/examples/`:

* `plugin_ipc_handshake.jsonl`
* `plugin_ipc_disable.jsonl`

The handshake, disable and desktop-restart flows are also covered end to end by
`rust/apps/desktop/src/plugin_ipc.rs` tests, which run the real server and the
real `nf-plugin` client in one process against a temporary socket (a unique
named pipe on Windows).

---

## 8. Compatibility and privacy

* The protocol is local-only. It performs no telemetry and opens no network
  connection.
* A desktop that does not run the endpoint is normal: the plugin keeps its
  disconnected fallback, offers instructions, and the banner action opens the
  instruction help window.
* Removing a field is a breaking change. Adding a field is not.
* There is no remote command surface: only status and disabling systemwide
  correction are accepted.
