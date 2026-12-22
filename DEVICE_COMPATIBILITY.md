# Hardware qualification

Detected devices are untested until the following checks have passed on the exact hardware and OS combination. No vendor model is pre-approved.

| Device category | Playback/pairs | DAW bypass | Format/buffer changes | Unplug/wake | Status |
|---|---|---|---|---|---|
| Built-in output | Pending | Pending | Pending | Pending | Untested |
| USB class-compliant DAC | Pending | Pending | Pending | Pending | Untested; no writable Core Audio master on observed original iD14 |
| Audient / Focusrite / MOTU / SSL / UA Volt | iD14 original MKI only; no family inference | Pending | Pending | Pending | Other models and revisions untested |
| HDMI / DisplayPort | Pending | Pending | Pending | Pending | Untested |
| Thunderbolt interface | Pending | Pending | Pending | Pending | Untested |
| Windows built-in output (Realtek) | Speakers and headphones, each with its own sound | Pending | Pending | Pending | Verified on one HP ProBook 445 G8, Windows 11. Other Windows outputs untested |
| Linux built-in output (PipeWire, ALSA) | Pending | Pending | 44.1 kHz and S16LE applied and confirmed on a running stream; Default removes the rule | Pending | Format writes verified on HDA Intel PCH, PipeWire 1.6.12, WirePlumber 0.5.21. Other Linux outputs untested |

Test 44.1, 48 and 96 kHz and buffers from 32 to 1024 frames where supported. Test each output, fades, bypass with system playback, input recording with a DAW, unplug/replug, sleep/wake, permissions and Core Audio restart in a controlled session. For room measurement, also test the chosen output and input pair, including a loopback channel where available. Do not run daemon restarts or disruptive format tests during real recording sessions.

## Windows measurements

- HP ProBook 445 G8, Realtek speakers and headphones, Windows 11 Home 25H2 (26200.8037), 2026-12-22. Secure Boot, test signing and Memory Integrity were off. PCs with one of them on are untested.
- The sound of an output was recorded with WASAPI loopback while a tone played. An EQ of -12 dB lowered the tone by 12 dB, and the original sound came back when Neutrafi was switched off or closed.
- Speakers and headphones played at the same time, each with its own EQ and route. A change on one left the other as it was.
- Install, update over the running app and uninstall worked. After the uninstall, the audio settings in the registry were the same as before the install, apart from counters that Windows keeps itself.

## Linux measurements

- HDA Intel PCH, output "Built-in Audio Digital Stereo (IEC958)", PipeWire 1.6.12, WirePlumber 0.5.21, 2026-12-20. Two runs: the first before the fixes below, the second with them.
- A Neutrafi rule set 44.1 kHz and S16LE. The stream ran at S16LE 44100 Hz while playing (pw-dump Format), and the read-back matched.
- WirePlumber's duplicate-name suffix changed the node name across the restart: `alsa_output.pci-0000_00_1f.3.iec958-stereo.99` before the first write, `alsa_output.pci-0000_00_1f.3.iec958-stereo` after it. The first rule matched only the old name, so it never applied and the write reported the device as not found. Rules now match the base name with an optional `.N` suffix.
- With a rule in place the node offered only the forced values (one rate, one bit depth). Neutrafi now stores the values the node offered before its first rule and reports those.
- Second run, with the fixes: the rule matched the base name through WirePlumber's regex, 44.1 kHz and S16LE ran on a playing stream, the node still offered every rate (44.1 to 192 kHz) and both bit depths (16, 32) while the rule was in place, and Default for both values removed Neutrafi's file. After the last restart the output was back at 96 kHz S32LE, with the default output and volume unchanged.
- Checked on one PC on 2026-12-22: an Audient iD14 (USB) at 96 kHz with PipeWire 1.6.12 and WirePlumber 0.5.21. Routing, volume, EQ, quit and crash recovery worked.
