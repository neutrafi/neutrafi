# Hardware qualification

Detected devices are untested until the following checks have passed on the exact hardware and OS combination. No vendor model is pre-approved. Earlier results below were gathered with the removed Swift app and must be repeated against the Rust desktop app before they count.

| Device category | Playback/pairs | DAW bypass | Format/buffer changes | Unplug/wake | Status |
|---|---|---|---|---|---|
| Built-in output | Earlier live callback pass (Swift app) | Pending | Pending | Pending | Physical output unverified with the Rust app |
| USB class-compliant DAC | Earlier iD14 live callback pass (Swift app) | Pending | Pending | Pending | No writable Core Audio master on observed original iD14; physical output/loopback unverified |
| Audient / Focusrite / MOTU / SSL / UA Volt | iD14 original MKI only; no family inference | Pending | Pending | Pending | Other models and revisions untested |
| HDMI / DisplayPort | Pending | Pending | Pending | Pending | Untested |
| Thunderbolt interface | Pending | Pending | Pending | Pending | Untested |

Test 44.1, 48 and 96 kHz and buffers from 32 to 1024 frames where supported. Test each output, fades, bypass with system playback, input recording with a DAW, unplug/replug, sleep/wake, permissions and Core Audio restart in a controlled session. For room measurement, also test the chosen output and input pair, including a loopback channel where available. Do not run daemon restarts or disruptive format tests during real recording sessions.
