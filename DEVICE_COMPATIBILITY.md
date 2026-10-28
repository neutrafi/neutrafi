# Hardware qualification

Detected devices are untested until the following checks have passed on the exact hardware/OS combination. No vendor model is pre-approved.

| Device category | Playback/pairs | Media keys | DAW bypass | Format/buffer changes | Unplug/wake | Status |
|---|---|---|---|---|---|---|
| Built-in output | Live HAL callback pass | Pending | Pending | Pending | Pending | Physical output, keys and focus remain unverified |
| USB class-compliant DAC | iD14 live HAL callback pass | Pending | Pending | Pending | Pending | No writable Core Audio master on observed original iD14; physical output/loopback unverified |
| Audient / Focusrite / MOTU / SSL / UA Volt | iD14 original MKI only; no family inference | Pending | Pending | Pending | Pending | Other models and revisions untested |
| HDMI / DisplayPort | Pending | Pending | Pending | Pending | Pending | Untested |
| Thunderbolt interface | Pending | Pending | Pending | Pending | Pending | Untested |
| Multiple independent devices | Pending | Pending | Pending | Pending | Pending | Experimental |

Test 44.1, 48 and 96 kHz and buffers from 32 to 1024 frames where supported. Test enabled/disabled volume keys, each mapped pair, correlated stereo mono summing, fades, process bypass with system playback, input recording with a DAW, unplug/replug, sleep/wake, permissions and Core Audio restart in a controlled session.

Group qualification requires several hours with two independent devices, then two devices plus HDMI. Record xruns, clock drift, channel mapping, format changes and single-device loss. Do not run daemon restarts or disruptive format tests during real recording sessions.
