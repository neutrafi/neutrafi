# Architecture

The UI sends commands to a main-actor `AudioEngineCoordinator`. It queues lifecycle transactions and coalesces superseded route requests using a generation number. `LiveAudioBackend` is an actor; it owns the Core Audio session and keeps blocking HAL operations away from the UI actor. The device-volume path is separate from the processing engine: it discovers public Core Audio master controls (device scalar, output/main volume controls, and VirtualMain), excludes per-channel and input controls, and only writes after explicit user confirmation and readback.

USB Audio Class compliance describes streaming and permits optional Feature Unit controls; it does not promise a writable master volume. Neutrafi does not seize USB interfaces or issue raw control transfers. For an output with no public writable Core Audio master, software processing attenuates audio routed through Neutrafi, while the interface's hardware monitor encoder and direct/DAW paths remain independent. Vendor-specific controls need a separate model/driver-qualified integration rather than guessed UAC entity IDs.

VolumeKeys publicly describes a software-controlled Core Audio output route and explicitly leaves Audient's hardware encoder in control of physical monitor level; it does not publish enough implementation detail to reproduce its internal routing mechanism. Apple's process-tap/aggregate path is a documented driver-free software route and is already the basis of Neutrafi. `CoreAudioTapKit` documents the useful one-clock topology: one device-scoped tap, the physical output as aggregate clock master, drift-compensated tap, and one IOProc that processes and writes the output. `tomjamfos/dac-volume-control` is a contrasting BlackHole route: it requires a third-party virtual device and asks the user to select that route as system output; that is not needed to try Neutrafi's current tap path and introduces additional install/default-routing/bypass failure modes. The linked `audiotechx/iD14mk2VolumeControl` repository contains a closed-source Windows executable and a launcher, not source code. `r00tman/mymixer` exposes useful transport mechanics but uses libusb interface claiming and iD14 MKII-specific entity/selector IDs. The `ph4113n/audient-id-volume-control` source instead calls Audient's installed Windows driver API for its verified MKII identifiers. These are not portable universal UAC masters.

USB class specifics observed in the references: Feature Unit master controls use channel zero only when advertised; standard UAC1/UAC2 Feature Unit selectors assign mute `0x01` and volume `0x02`. The examples' Audient speaker path uses selector `0x12` and entity `0x36`, which is not the standard Feature Unit volume selector. Never infer these identifiers for another model or claim a channel-by-channel control is a master.

```text
Menu / shortcuts / HUD / preset settings
             ↓
AudioEngineCoordinator → versioned local JSON
        ↙                ↘
DeviceCatalog          LiveAudioBackend actor
(shared device scalar)       ↓
                       SystemAudioSession
   private process tap (excludes self and configured bundle IDs)
   private aggregate (physical destinations + tap)
             ↓
C IOProc: tap buffers → DSP → calibrated channel maps
             ↓
Output devices / experimental group
```

User-facing units are deliberately scoped: physical Device volume is the device's Core Audio master scalar shown as 0–100% and affects all clients of that device; Neutrafi master/app levels are signal-amplitude percentages in the software tap; calibration and EQ gains remain dB; balance is pan; processed peaks/spectrum are dBFS. These percentages are not acoustic loudness or a promise of equivalent device curves. Device hardware properties are capability-checked on discovery and writes are UID-re-resolved/read back after the user confirms the shared effect.

The aggregate's first physical device supplies its clock. Other physical members and the tap have drift compensation enabled. Output channel offsets derive from observed stream channel counts; a physical device may expose several streams. All active callback formats must be native packed Float32. Group devices must already have matching nominal sample rates; no physical device rate is changed automatically.

Only the aggregate's tap input stream is enabled for this IOProc. Physical input buffers are disabled with `kAudioDevicePropertyIOProcStreamUsage`. The tap is identified after the complete physical-input channel prefix; an incomplete or ambiguous layout is rejected. Separate input-only devices are not aggregate members. Existing DAW clients retain their independent input IO.

A single destination that is also the macOS output uses a device-scoped tap instead of the stereo global tap, so the tap clock follows that device's current stream and its rate rather than the system default output's rate. That tap may carry more than two channels; the engine then processes the selected pair and passes every other channel of the device through at unity, so monitor mute or attenuation never silences unselected interface outputs. The device tap is used only when the device exposes one output stream containing all of its output channels, and it is frozen after the first callback. Every other case (cross-device routes, groups, multi-stream devices) keeps the stereo global tap and its strict rate equality checks.

Each application tap is a private `CATapDescription(stereoMixdownOfProcesses:)` over the process objects that currently belong to that bundle ID. The tap set is fixed for a session, so an application that starts or stops producing audio changes the environment fingerprint and rebuilds the session; its level never does. An application listed in both the monitored set and the bypass list keeps the bypass. The engine sums every app pair into the DSP input with that app's own gain, bounded to unity, so a per-app setting can attenuate or mute but never boost.

DSP state and channel maps are allocated before IO begins. The callback is entirely C and performs no Swift or Objective-C retain/release. Control values use a bounded seqlock snapshot; if the writer is in progress, a callback keeps its previous values rather than waiting. Master controls and per-destination stereo trims ramp; balance is attenuation-only pan computed in Swift (`LevelMath.stereoGains`), so the master*route product stays bounded to unity per channel. EQ stages (correction → graphic → parametric → bass) adopt staged coefficients without resetting filter state and crossfade on enable. An always-on lookahead limiter ceilings the mix at 0 dBFS and adds 128 frames of latency (~2.7 ms at 48 kHz); excluded DAW processes bypass it entirely on their native path. The callback publishes a block-peak hold of the processed mix through relaxed atomics; the coordinator polls it with metrics and resets it once per window for the menu-bar peak readout and the silent-poll counter. Coefficients are rebuilt when a session's rate changes.

The synchronized IOProc does not need a ring buffer between capture and render. Separate SPSC taps carry processed-mix samples to the off-callback spectrum analyzer and optional WAV recorder. Recording is off by default, drains every 20 ms, reports overflow and ends when the session changes. Its presence does not imply that independent unsynchronized output callbacks are supported.

## Lifecycle and recovery

Startup resolves saved UIDs, creates the process tap, builds and waits for the aggregate, validates stream formats, creates a silent C engine, registers the IOProc, disables physical input streams, starts IO and fades into the requested state. Partial failures unwind all acquired resources. Normal teardown stops IO, unregisters the callback, destroys the aggregate and tap, then frees DSP storage. If a driver refuses callback removal and aggregate destruction, callback memory is retained until exit to avoid a use-after-free.

Device and process property listeners trigger refreshes; a two-second poll also catches missed notifications. The coordinator compares the current environment with the running session's fingerprint so a change deferred during the three-second startup quiescence window is not forgotten. Every rebuild request carries a fixed-literal reason logged and surfaced in diagnostics. Startup remains Starting until actual callbacks arrive, with a 30-second grace period for permission/startup. Timeout restores native playback and requires Reconnect. Once active, six elapsed seconds without callback progress trigger recovery; notification bursts do not accelerate the watchdog. Automatic failed-start retries are bounded and time-based. Sleep stops recording and processing; wake enumerates and rebuilds. User-requested reconnect resets the retry count.

`mutedWhenTapped` restores the original macOS output when reading stops. The software maximum does not affect that restored path. The persisted legacy `silence` fallback means stop processing/restore playback in this implementation; a true global silent fallback is deliberately not exposed because it conflicts with fail-open behavior.

The custom OSD is independent of tap interception: it uses a public status-bar window level and pointer-screen placement. When the optional focus-taking preference is enabled, showing it temporarily activates Neutrafi and makes the panel key; dismissal reactivates the previously frontmost application. This OS-level focus/stacking behavior requires manual validation.

## Unified output-volume control

One control surface drives whichever technique the selected output actually supports, chosen by a capability probe and reported with a tier badge: Core Audio master scalar, VirtualMain, a main-element AudioHardwareControl volume object, a direct USB Audio Class node, a vendor API, or Neutrafi's own software gain. Earlier tiers control more of the real signal chain; the software tier never touches the device. A read-only level is reported as information and never occupies the active tier, and a device with no writable level falls back to software while audio keeps flowing.

For USB interfaces that publish no Core Audio volume, the facade can address a verified device node over EP0 class control transfers. Discovery parses the device's own configuration descriptors (UAC1/UAC2 Feature Units and Extension Units) without claiming any interface; writes go through an explicit allow-list with three rules: a hardware-verified per-VID:PID vendor node (Audient iD14 MKII monitor level, entity 0x36 / selector 0x12, channel 0), a standard UAC Feature-Unit master on channel 0 that the descriptor traces to the Output Terminal, and per-channel Feature Units, which are permanently forbidden. Per-channel Feature-Unit volume is never written — on Audient hardware it is asymmetric and would masquerade as a master. Every write is confirmed once per device, verified by readback, and values map to amplitude percentages (100% = 0 dB, 50% = −6 dB). If another process holds the device user client, the open fails closed and the UI says the hardware level is in use rather than guessing.

## Deferred features

No virtual driver, per-app EQ or per-app routing, MIDI/OSC server, remote controller, output delay alignment, Sparkle feed or automatic publishing is included. Groups are experimental until hours-long independent-clock hardware tests pass.

Per-route balance, graphic/parametric/correction EQ, peak/spectrum metering and optional processed-mix recording are implemented on the single synchronized IOProc path (global or device-scoped tap). Per-application volume is implemented on the same path: each monitored application is excluded from the main tap, given its own stereo process tap in the same aggregate, and summed into the DSP input at its own live gain. Per-app EQ, per-app routing and a per-app mixer remain separate work; software boost above 0 dB, Audio Unit hosting and virtual endpoints still need separate architecture and hardware/distribution qualification; see `the project status`.
