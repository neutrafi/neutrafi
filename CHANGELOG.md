# Changelog

All notable changes to Neutrafi are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The phone app keeps a redacted event log for seven days: pairing, connection, survey steps, microphone permission and errors, one line each, at most 1 MB. Settings › Phone log shares it as a text file through the system share sheet, or sends it to the desktop, which saves it next to the app log as `phone.log.<day>`. IP addresses, pairing codes, tokens, keys and audio are never written.
- Local protocol 1.6 adds the `phone_log` message and capability. The desktop accepts it only from a paired, authenticated phone, redacts it again and refuses text over 128 KiB.
- Settings › Diagnostics shows audio dropouts since launch (overloads, underruns and panics on macOS). The counts are in the hardware-check report, and a log line is written once a minute when one changes.
- The desktop app writes a daily log file to its log folder. It keeps seven days and at most 10 MB, and redacts paths, account names, IP addresses and secret values. Set `log_level = "debug"` under `[diagnostics]` in `config.toml` for more detail, then restart.
- A crash writes a `crash-<time>.txt` report to the log folder with the panic message, location and backtrace. Paths, account names, addresses and secrets are redacted. Nothing is uploaded.
- Settings › Diagnostics › Export report saves one `Neutrafi-report-<time>.zip` with the hardware check, the recent logs, crash reports, phone logs and system details. Everything in it is redacted again and it is never uploaded. The zip stays under GitHub's 25 MB attachment limit by leaving out the oldest logs, and says which it left out.
- Settings › Diagnostics › Report on GitHub opens the bug report form with your version, system, overall check result and check table filled in. Attach the saved zip to the issue yourself. Log lines never go into the link.
- After an unexpected quit, the main window shows "Neutrafi quit unexpectedly" with Save report, Report on GitHub and Dismiss. Each crash is offered once.
- The hardware check reports on Linux and Windows: the operating system name and version come from the system, the Core Audio sweep and loopback checks show as not available there, and the report names the real platform instead of macOS.
- A window that hits a display error shows "Neutrafi hit a problem" with a Reload button instead of a blank screen. The error is written to the log.
- App rows show a live activity bar: on Windows for every playing app, on macOS for apps with their own level, mute or ducking role. Linux hides it.
- The survey Target step has Save as… during a first measurement. Named targets stay in the survey draft and are saved into the room profile that Apply creates.
- Correction strength Advanced has a custom Range (from and to in Hz) and Reset to automatic. The range is saved with the draft, must stay inside the microphone's range, and redesigns the filter when it changes.
- The level check's raw meter shows RMS, peak and noise floor for the full band, 20–200 Hz, 200 Hz–2 kHz and 2–20 kHz, for both wired and phone level checks.
- Saved microphone calibration files show their curve and the first and last characters of the file's SHA-256 hash. Older saved entries without a hash still show.
- Settings › HUD turns the volume display off or on. The preference is `osd` under `[hud]` in `config.toml`, on by default, and applies live.
- First public alpha: system-wide EQ, headphone correction, room correction with the phone as the measurement microphone, profiles, the Monitor Correction plugin (CLAP, VST3, AUv2) and the phone companion. See the README for details.
- The profile chip shows how long ago a room profile was measured. Settings › General sets a re-measure reminder (off, 1, 3 or 6 months; 3 by default), and Home shows it when it falls due.
- A room target library for speaker correction: research and standards cards with their sources, Pro curves, two-curve compare, Bass and Treble fine-tune, Night and Dialogue add-ons and up to 16 saved targets. Choose it in the survey or switch it later on the Sound page without measuring again. Saved targets are also in the menu bar's Target submenu and on the phone's target step.
- A custom room target: start from a card, drag or add points, import a REW or CSV house curve and export it as REW text.
- Listen before applying: a level-matched Before/After compare on whatever is playing, a switch between your target and the one you compared it with, and an optional five-round blind test.
- During a phone measurement the phone shows each survey step and can answer it: confirm the setup, choose the area, skip or stop, remove spots, pick the target and strength and continue past them, compare and run the blind test.
- Find your speakers by holding the mic at each speaker's grille. The desktop places both speakers from the clicks, and Swap channels plays each speaker's sound on the right side.
- With live locating, a spot is measured by itself once the mic holds still inside the next ring, and the phone ticks when it enters the ring. A spot that moved, clipped or had noisy bass is measured once more, then you choose Retry or Skip.
- Refine a saved room measurement: add spots later from All set or the Calibrate hub without repeating setup or finding the speakers. The same room profile is updated.
- Calibrate a phone's microphone against your measurement mic from Setup: three pairs of recordings at one spot make a calibration file, saved under the phone's name, so correction with that phone can cover the full range.
- Set your levels works with the phone as the mic: the phone hears the test sound through its live locating stream.
- Live locating works with a wired measurement mic on the Mac too, not only with the phone.
- The desktop and the phone show how far a phone recording has got.
- System-wide shortcuts: record a key combination for common actions in Settings › Shortcuts, or write them under `[shortcuts]` in `config.toml`. On Linux Wayland the desktop portal asks for permission and may assign another key.
- Open at login: Settings › General turns on a login item that starts Neutrafi hidden in the tray.
- Output fallback works when an output disconnects: the system's choice, your own priority list, the built-in speakers, the previous output, or silence. With Return when it reappears, Neutrafi goes back to the lost output, and the priority list moves to a better output as soon as it connects. Edit the list in Outputs or under `[outputs]` in `config.toml`.
- The desktop app is also its command-line tool: `neutrafi status`, `output`, `volume`, `mute`, `correction`, `profile` and `app` commands control the running app over its own local control socket, start it hidden in the tray when needed, keep one running copy, and move the offline EQ tools under `neutrafi tools`. The desktop binary replaces `nf-eq`.
- Each app row shows the app's real icon. The letter square stays when there is none.
- A new website, built with Next.js and Fumadocs, in light and dark: a landing page in the app's Liquid Glass style with targets, the plugin and phone, project status, what's new and an FAQ, and documentation with step-by-step guide pages that show clips recorded from the real app, troubleshooting, a glossary and developer pages.
- The Apps page lists every app playing sound, pinned apps and apps with a saved level or mute, updates live and has no limit of 8. Apps can be pinned or hidden, app levels can boost up to 200 percent on macOS (150 on Linux, 100 on Windows), and Linux and Windows use the system mixer.
- Per-app volume and mute on Linux and Windows, using PipeWire's, PulseAudio's or Windows' own volume mixer. Every stream of an app follows one level, with up to 150 % on Linux and 100 % on Windows.
- The Monitor Correction plugin profile picker has Load file… to load a hand-edited correction JSON file from the system file dialog. The background worker reads and validates it, the header shows the file's name, and an invalid file keeps the last good correction with the parser's line and column in the red notice.
- The phone can switch the desktop's output from the Output card on Home. The picker lists the same outputs as the desktop Outputs page in the same order and switches through the same path, including profile bindings and output fallback. It needs protocol v1.5 on both sides; older desktops keep the card read-only.
- The phone has an Appearance card in Settings with the seven accent colours as round swatches. The choice is stored on the phone, applies at once, survives a restart without a colour jump and is independent of the desktop's accent; Graphite stays the default.
- On Windows 11, hovering the maximise button for a moment opens the snap layouts picker over it. Choose a layout to snap the window into that zone, or click the button to maximise and restore as before.

### Changed

- The Tone stage is now called EQ everywhere, including the profile file key.
- Phone connections now use the aws-lc-rs crypto library, so a phone that supports it agrees post-quantum TLS keys with the desktop. Existing pairings keep working.
- The Monitor Correction plugin now builds on nice-plug 0.4 and nice-plug-egui 0.6 with egui 0.37. Its parameters, saved state and editor look stay compatible, and the plugin framework is no longer vendored.
- Import correction saves a normal Profile from a room measurement or a finished correction, with stereo left and right filters, a fit difference for finished corrections, and profile JSON, CamillaDSP 4.1 YAML and 32-bit float WAV export at a chosen rate. A saved Profile is not active until you choose Use now.
- Follow system output switched off now keeps the output you chose in Neutrafi and switches back when the system changes output by itself. It stops after three switch-backs within ten seconds until you choose an output again.
- Fresh installs start with only the Flat profile active. Existing profiles, including an unchanged Studio room, stay as they are.
- The Compare note stays on this computer when you leave the screen and comes back the next time. Clear the field to empty it.
- On Windows, Alt+Shift with the volume keys changes the volume in 1 % steps.
- The volume display fades out over 200 ms after its 1.5 s hold instead of disappearing at once, and a new volume change shows it again at full strength. It still does not fade when the system asks for reduced motion.
- Windows, Linux and macOS use the app header as their title bar with our own minimise, maximise and close buttons, or keep the system title bar; `[window]` in `config.toml` and the Appearance page in Settings choose the title bar and whether the buttons sit on the left, right or follow the desktop. On macOS the real window buttons stay in the header, on the left or mirrored at the right.
- On Linux the desktop app's dialogs use the XDG desktop portal instead of GTK, matching the plugin's file dialog.
- The Monitor Correction plugin editor uses Inter for text and JetBrains Mono for the wordmark, numbers and overline labels.
- The Monitor Correction plugin editor footer shows a status dot, the latency reported to the host and an amber Bypassed state when bypass is active; Appearance names the selected accent and marks Graphite as Default; the response graph grid uses 6 dB steps; sliders show their label, track and value in one row instead of running across the panel. The plugin also ignores a relative `XDG_DATA_HOME` when locating desktop profiles.
- The phone's target fine-tune uses sliders, the speakers step draws the speaker being asked about, and a rejected spot shows its measure status dot in the warning colour.
- The website now uses true black in dark mode and light grey in light mode with a soft neutral glow. Only the colours changed.
- The default theme now uses true black in dark mode, pure white in light mode and untinted neutral greys across the desktop app, plugin and phone.
- Your preferences now live in one file you can edit by hand, `config.toml` (`~/.config/neutrafi/` on Linux and macOS, `%APPDATA%\neutrafi\` on Windows). Edits apply at once, the app keeps your comments, and it never overwrites a file with a mistake in it. Settings › General shows the path, an Open button and any mistake with its line. Preferences saved by earlier builds start again from the defaults.
- Speaker calibration is one flow for everyone instead of Quick or Detailed. You choose "Just my seat" or "Whole sofa", can stop after 5 spots and measure up to 15, and pick a correction strength (Gentle, Normal or Strong). Unfinished surveys from the old flow resume where their step still exists.
- Setup is one card of what was found automatically: microphone, output, channels and timing. Change opens every picker in one sheet. The Calibrate hub leads with Calibrate speakers and an optional card for pairing the phone, which shows the pairing QR and code in place.
- Set your levels walks one prompt at a time (volume, mic gain on an interface, test sound) and names one fix when the level is off. When a USB mic clips, the test sound and the sweeps play quieter by themselves.
- Results show the left and right averages, each spot as a faint line with the spread across spots, room modes, RT60 and the arrival and level differences between the speakers. A spot is left out of the average only when you untick it. Strength shows Gentle, Normal and Strong as cards with their limits beside the predicted curve.
- Apply saves, turns on and checks the new filter at your seat by itself. If it measures worse than your previous filter, the previous one is kept unless you choose the new one, and All set shows the re-measure reminder before the survey closes.
- Room measurements with the phone play a short click before and after each sweep. The desktop uses the clicks to measure and undo the phone's clock drift, and shows no drift warning when the clicks corrected it.
- The phone guide and README now say the demo covers volume, profiles, outputs and a simple measurement, while the step-by-step guided measurement needs a real desktop. They describe switching the output and the phone's Appearance accent card.
- Remote can be remembered across desktop restarts: Settings › Remote devices and Pair a phone save `[remote] enabled` in `config.toml`, and Neutrafi starts the listener at each launch, including a hidden start, until the switch turns it off. Starting a phone measurement turns Remote on for that run without saving it. If the port cannot open at start, the app starts anyway and Settings › Remote devices shows why.
- The desktop tells the phone and mDNS the computer's name instead of Neutrafi, and the phone reports its model instead of Neutrafi Remote. Privacy copy says the computer's name is visible on the local network while Remote is on.
- The volume overlay and tray popover can only call the commands they need, and the app's content security policy is stricter.
- One phone build can show the demo desktop and connect to a real desktop. The real transport is the default when the native `neutrafi-pinned-ws` module is in the build, Expo Go says that build can only show the demo, Try the demo desktop works in every build, and six digits are a real pairing code when the real transport is present. A restart reopens the demo in demo mode and reconnects to the desktop after a real pairing.

### Fixed

- The volume OSD shows long device names in full.
- On macOS, VoiceOver, Voice Control and Switch Control can open the menu bar popover, and VoiceOver names the icon Neutrafi.
- Import and Export in the menu bar popover's profile manager now open the main window and show the file dialog there, instead of closing without a dialog.
- Saving `config.toml` from another app no longer briefly applies default settings while that app is still writing the file.
- On Windows, the volume-key hook stops reliably: turning volume keys off right after on can no longer hang the app, and the stop signal can no longer reach another thread.
- On Windows, the Monitor Correction plugin checks that the pipe it connects to belongs to your user by the pipe's owner, not by the server's process ID. A reused process ID can no longer pass that check.
- macOS keeps audio playing uncorrected and shows an error instead of quitting if Correction hits an internal error. Restart Correction to try again.
- Switching the Monitor Correction plugin's Correction off or on, or toggling Bypass, while audio plays now crossfades over 10 ms instead of clicking. Once off, a legacy stored correction still passes audio through bit-exact.
- The Monitor Correction plugin meter now shows signal for legacy stored corrections while Correction is off or bypassed; the bypassed audio stays bit-exact.
- A microphone file saved straight after choosing it in the browser preview now keeps its SHA-256 fingerprint. Save could store it without one if pressed before the hash was ready.
- An imported impulse response or REW export shows and saves its own file name as the source, instead of a temporary or `pasted-rew-export.txt` name.
- Remote rejects a malformed phone microphone frame whose sample index would overflow.
- The import page accepts REW text exports and microphone calibration files with a third phase column, as REW writes them. The phase column is ignored.
- Paired to a real desktop, the phone app now reads the desktop's capabilities and survey resume hint. The output card switches outputs instead of staying disabled, and an unfinished survey resumes at the right point.
- On macOS, Correction on an output that has its own inputs, such as an audio interface or BlackHole, no longer plays that device's input or silence instead of system audio when no app has its own level.
- An unreadable profile file is logged once instead of on every profile refresh.
- When saving the list of paired phones fails, pairing and forgetting a phone now leave the list as it was. Before, a phone whose pairing failed could still connect until the app restarted, and a phone that failed to be forgotten came back after a restart.
- During a room survey, a phone capture that the desktop refuses partway now restarts from its first chunk. Before, later chunks could be accepted without the refused ones, so the capture silently lost audio, and a retry of the same point was refused.
- When the desktop ends a room survey, it now counts the phone as having left. Before, it kept advertising an active survey, and a later microphone request waited for a phone that was no longer there instead of failing at once.
- The live macOS tap leaves out Neutrafi's own output, so system audio is no longer re-captured, fed back or muted while Correction runs.
- On macOS, per-app levels and mute now work when the output is a loopback device such as BlackHole or runs at a different sample rate from the tap (48 kHz against a 96 kHz output), so boosted apps reach the limiter.
- Changing room, headphone or EQ filter banks now crossfades the old and new filters instead of clearing their state, so no click sounds when a band is added, removed or retuned.
- Speaker arrival alignment now uses an exact Kaiser-windowed sinc delay instead of linear interpolation, keeping the level within 0.05 dB up to 20 kHz. Without a speaker delay the correction stage passes samples straight through with no added latency; with one, the plug-in reports its 24-sample (0.54 ms at 44.1 kHz, 0.50 ms at 48 kHz) delay to the host.
- Filter cascades now keep the signal in 64-bit floating point between every stage, preamp and gain ramp, so boosts and cuts no longer take 32-bit rounding between bands.
- The live safety limiter is now a true-peak limiter with 4x oversampled detection, a 1.5 ms lookahead and a ceiling that follows the profile's limiter ceiling (default -0.3 dBTP), so inter-sample overs stay below it; the 1 kHz +6 dB THD drops from 0.15% to 0.023%. The desktop chain reports its total latency: 66 samples, 1.50 ms at 44.1 kHz, and 72 samples, 1.50 ms at 48 kHz, or 24 samples more when speaker delay is on (90 samples, 2.04 ms at 44.1 kHz, and 96 samples, 2.00 ms at 48 kHz).
- The Android phone app now shows Offline at once when the desktop closes the connection (Remote turned off, the app quit). Before, it kept saying Connected for up to 20 seconds.
- The phone profile sheet now says it switches the active profile and its correction, which matches the profile switch command; it does not claim to switch the output or target.
- The phone tab bar and picker sheet now have opaque fills, so text behind them no longer shines through in light or dark mode.
- Phone pairing instructions now name Settings > Remote devices > Pair a phone on the desktop, and the manual certificate field asks for the long code under Settings > Remote devices > Details.
- The phone's manual desktop address field starts empty with `192.168.1.24` as its placeholder; the port keeps its real default `47931`.
- A failed phone pairing now keeps the desktop address, port, certificate pin and open manual part; only the six-digit code is cleared.
- The phone no longer shows a made-up latency or a fixed re-measure age on Home. The Output card shows the real output name and sample rate, and the re-verify card opens Calibrate.
- The phone no longer invents survey names, point counts, latency, SNR defaults or permission states. Pair shows the real output and rate or omits the line, Calibrate shows the real survey or resume numbers and otherwise says no measurement is running, the local network row appears only after a live connection, and the camera and local network permission texts say computer instead of Mac.
- The phone now notices a lost connection: it shows Offline, stops a running capture or survey, clears held bypass and disables controls while offline. It reconnects automatically after 1, 2, 5, 10, then every 20 s in the foreground, at once on returning to the foreground or pressing Reconnect, and both sides keep quiet sockets alive with a 10 s ping and a 30 s silence timeout.
- The protocol privacy section now says phone captures are deconvoluted and kept as impulse-response WAV and JSON files for 30 days, clearable in Settings, Privacy.
- Settings Reconnect now connects again with the saved pairing instead of opening the pair screen, and the protocol panel says discovery is not built into the app; phone copy says desktop instead of Mac.
- The phone refuses a desktop address outside the local network in QR and manual entry, including lookalike names, leading-zero IPv4 and IPv4-mapped IPv6.
- The phone compares the desktop certificate pin in constant time as SHA-256 bytes, refuses a malformed pin, and Android now reports a mismatch as `pin_mismatch`.
- The phone asks for microphone permission when you join a measurement on both iOS and Android, before live locating needs the stream.
- The phone no longer shows Next point or Re-do controls during a desktop-led measurement; they stay in the demo, and a line says the next point is started on the computer. Disconnect now leaves the survey on the desktop too.
- The phone now offers the `remote_actions` capability, so it receives each measurement step from the desktop and can answer it; a rejected spot now offers Retry and Skip on both sides.
- Forgetting a paired phone on the desktop now closes its open connection, drops its session tokens and ends any survey or microphone stream it had.
- Forgetting a phone on either side now removes the pairing on both sides; a phone the desktop forgot clears its token and pin and returns to pairing with a plain reason.
- Verify in the tray popover starts the room measurement, or opens verification when a room profile is saved, the same as Verify now on Home.
- A new room survey in the desktop app starts without a made-up microphone, output or timing test, and a draft saved with mock devices resumes without them.
- `neutrafi status` and `neutrafi correction` report `Not running` when the switch is on without the live audio path, and on systems without an engine the Correction command still saves the choice.
- On Linux the output list refreshes by itself after PipeWire or PulseAudio restarts: the device monitor reconnects with a 1 s to 30 s backoff and sends a change event.
- The hardware check disables sweep playback and loopback on Linux and Windows and says they need macOS, instead of failing when pressed.
- Tab tooltips show Ctrl+1 to Ctrl+7 on Linux and Windows instead of Command shortcuts.
- The desktop app says `this computer` instead of `this Mac` in profile, pairing, calibration, level, measurement and remote text on every system, shows the online pairing step as `Open Neutrafi Remote on the phone`, and says `System follows your system setting` in Settings.
- Room modes and RT60 bands on the Results step use the same rounded Hz and kHz format as the other frequency labels.
- The demo room skips the seat verification, says so, and finishes with Done instead of trying a live sweep, and its exit dialog no longer mentions a sweep.
- On systems without the live engine or room measurement, the app says so plainly instead of offering Start or a room measurement that cannot run, and Setup no longer waits for microphone access.
- The header status pill, signal strip, popover, tray tooltip and `neutrafi status` show `Not running` in the warning tone whenever Correction is switched on but system audio is not running.
- The desktop app no longer closes by itself a moment after it starts on Linux.
- On macOS a connected Monitor Correction plugin no longer keeps the desktop app busy all the time.
- Room correction no longer adds the headphone 3 kHz ear-gain bump to speaker targets.
- The Monitor Correction plugin no longer applies a speaker profile's target twice.
- Android phones record measurements from the unprocessed microphone source when the phone offers it.
- The phone's Calibrate screen shows the real microphone permission instead of "Demo capture".
- On macOS the volume OSD and the menu bar popover show on whichever desktop or full-screen app is active, also after Neutrafi has run for a long time.
- A custom target named during the survey is kept in the room profile's saved targets.
- A resumed survey draws the measuring rings around the seat that was measured, not at their default positions.
- After the phone reconnects, live locating keeps the speakers it found and does not ask for the grille holds again.
- A phone survey no longer picks up the default measurement mic's calibration file.
- On Windows our own title bar no longer leaves an 11 px see-through gap around the window: the page runs to the window edge, the drop shadow stays outside it and the Mica backdrop behind the page is unchanged.
