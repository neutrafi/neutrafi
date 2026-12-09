# Draft: protocol v1.3, phone remote and mic streaming

**Status:** approved by the owner on 2026-12-09 (DECISIONS row 50). Draft for gate G0 of
[CALIBRATION_V2_PLAN.md](../../product/CALIBRATION_V2_PLAN.md) (slice F4),
2026-12-09. Once reviewed, W15 (remote) and C1 (streaming) fold the text into
[LOCAL_PROTOCOL.md](../LOCAL_PROTOCOL.md), `schema.json`, `examples/`,
`nf-remote-proto` and `mobile/src/protocol/`. Until then, LOCAL_PROTOCOL.md is
the only normative text.

v1.3 is additive on wire major 1, like 1.1 and 1.2. It adds three capabilities:

| Capability | Who advertises | Adds |
|---|---|---|
| `remote_actions` | server | `remote_view` events and `remote_action` requests: the phone acts as a remote for the desktop calibration flow (CALIBRATION_WORKFLOW §4) |
| `mic_stream` | client and server | Continuous phone-mic audio in binary frames, for locating by sound (C1, C4) and level checks (W6) |
| `motion` | client | `motion_state` events, so the phone can report when it is held still (C5) |

## 1. Capability negotiation change

Today both readers reject unknown capability strings (`invalid_argument`),
so a peer that advertises a new capability breaks an older one. v1.3 changes
one rule:

> Readers MUST ignore capability strings they do not know, in `hello`,
> `hello_ack` and `auth_ok`. All other enums stay strict.

The effective set for a session is the intersection, reported in
`auth_ok.capabilities`. A feature is used only when it is in that set.

**Compatibility:** builds made before this change still reject the new names.
Neutrafi has not shipped a public release, so the rule lands now; the desktop
and phone must update in the same release. After the first public release, a
change like this would need a wire-major bump.

## 2. Phone remote (`remote_actions`)

The desktop stays authoritative. It tells the phone which step is showing and
which actions are allowed; the phone renders a phone-sized view and sends
actions. Either device can act; the desktop applies actions in arrival order.

### 2.1 `remote_view` (server → client event)

Sent when the survey step or its data changes, at most 4 per second (coalesced).

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `revision` | integer | yes | Increases with every view change. Actions carry it back. |
| `view` | enum | yes | One of the view ids below. |
| `actions` | array of action ids | yes | Actions the desktop accepts now. The phone shows only these. |
| `data` | object | yes | View-specific; shapes are fixed in W15 together with the D2 phone boards. |

View ids: `setup_confirm`, `speakers`, `levels`, `area`, `measure`, `results`,
`target`, `strength`, `listen`, `apply`, `done`, `error`.

### 2.2 `remote_action` (client → server request)

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `revision` | integer | yes | The `remote_view.revision` the user acted on. |
| `action` | enum | yes | See table. |
| `value` | object | no | Action-specific, see table. |

| Action | `value` | Effect |
|---|---|---|
| `confirm_setup` | — | Accept the detected devices |
| `choose_area` | `{ "area": "seat" \| "sofa" }` | Where the mic is guided (before capture only; positioning rule R2) |
| `start_capture` | — | Tap-to-capture when automatic capture is off |
| `retry` | — | Repeat the current capture |
| `skip` | — | Skip the current spot |
| `stop_here` | — | End measuring with the spots taken |
| `remove_spot` | `{ "pointId": string }` | Plain removal chosen by the user; the desktop never proposes it from a position (R2) |
| `pick_target` | `{ "targetId": string }` | Choose a room target |
| `fine_tune` | `{ "bassDb": number, "trebleDb": number }` | Target fine-tune |
| `set_addon` | `{ "addon": "night" \| "dialogue", "enabled": boolean }` | Target add-ons |
| `set_strength` | `{ "strength": "gentle" \| "normal" \| "strong" }` | Correction strength |
| `ab_select` | `{ "side": "a" \| "b" }` | Level-matched compare |
| `blind_answer` | `{ "trialId": string, "answer": "x" \| "y" }` | Blind test |
| `keep_previous` | — | Keep the previous profile after a worse verification |
| `apply` | — | Save and activate |

Replies: `ack`, or `error` with `invalid_argument` (unknown action, bad value),
`not_available` (action not in the current `actions`), or `stale_view` (new
code: `revision` is older than the current view; retryable; the phone redraws
from the next `remote_view`). Rate: counts as a control command (§11.2).

## 3. Mic streaming (`mic_stream`)

Continuous capture for locating clicks and level checks. Sweep captures keep
using `capture_request` / `capture_upload`.

### 3.1 Messages

`mic_stream_request` (server → client event):

| Field | Type | Required | Notes |
|---|---|---|---|
| `surveyId` | string | yes | |
| `streamNo` | integer | yes | 1–65535, unique per connection; tags binary frames. |
| `purpose` | `"locate"` \| `"level"` | yes | For the phone UI and logs. |
| `sampleRateHz` | integer | yes | Exactly `48000`. |
| `encoding` | string | yes | Exactly `"f32le"`, mono. |
| `frameSamples` | integer | yes | 480–4800 samples per binary frame (10–100 ms). |
| `maxSeconds` | integer | yes | 1–900. The phone stops by itself after this. |

The phone answers with `ack`, then sends binary frames. It answers `error
permission_denied` when the mic permission is off.

`mic_stream_stop` (either direction): `{ surveyId, streamNo, reason? }`. The
sender stops at once; the receiver discards later frames for that stream.

### 3.2 Binary frame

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
- No per-frame hash: TLS already protects integrity.
- The desktop never uses `capturedAtUnixMs` for timing. Timing comes from the
  audio itself (clicks, sample counts), as for sweeps.
- `OVC1` (§8.3) stays reserved and unused.

### 3.3 `position_update` (server → client event)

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
position (positioning rule R1, R2).

## 4. Motion (`motion`)

`motion_state` (client → server event, no reply): `{ surveyId, still: boolean }`,
sent on change and at most 10 per second. "Still" is a threshold on motion
magnitude over about 1 s (positioning rule R5). The desktop may combine it with
acoustic stillness.

## 5. Limits added

| Limit | Value |
|---|---|
| Open mic streams per connection | 1 |
| Binary frame | ≤ 1 MiB (existing), in practice 2–20 KiB |
| Stream data rate | 192 kB/s (48 kHz × 4 bytes) |
| `remote_view` events | 4/s |
| `position_update` events | 10/s |
| `motion_state` events | 10/s |
| Stream gap timeout | 2 s without a frame: the desktop stops the stream with `reason: "timeout"` |

## 6. Open questions for review

1. ~~Should the level check (W6) stream or use short bursts?~~ Decided: stream (`purpose: "level"`), row 50.
2. `remote_view.data` shapes wait for the D2 phone boards. Freezing them before
   D2 risks rework.
3. Is one stream per connection enough? Locating and level checks never run at
   the same time in the v2 flow.
