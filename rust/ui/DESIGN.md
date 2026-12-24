# Neutrafi — interface system

**Direction:** Liquid Glass.

**Surface:** one top-tab application shell. There is no sidebar. The shell is
`Home · Calibrate · EQ · Check · Apps · Outputs · Settings`; a 28 px signal
strip under the tabs reports the active signal path
(`Apps › Correction › EQ › Safety › Output`). The title bar carries the app
mark, output menu, the status of the main switch and the settings gear. `⌘1…7` /
`Ctrl+1…7` switch tabs; the tablist is a roving-tabindex ARIA tablist.
On Windows and Linux the header is also the title bar: 48 px high on Windows
with 46 × 32 caption buttons at the top right, and 46 px high on Linux with
24 px round buttons; the header reserves only the side or sides actually used
and the tab capsule stays centred between the brand and the tools. `[window]`
with `title_bar = "neutrafi" | "system"` and `buttons = "auto" | "left" | "right"`
chooses our title bar or the system one and the button side; `auto` follows
`gtk-decoration-layout` on Linux, `title_bar = "system"` restores today's
header on Windows and Linux, and macOS uses its real Overlay title bar with
the real window buttons on the left or mirrored on the right, or a system title
bar above the header.

**Modes.** Light and dark are authored peers and follow
`prefers-color-scheme` when the preference is `system`. The preference is stored
as `data-theme="system|light|dark"`; `data-mode="light|dark"` is the resolved
value used by CSS. Every token lives in [`src/styles.css`](src/styles.css).

**Glass.** Window, card, control, accent pill and recessed track layers, with
lit rims, a specular line and layered shadows (see the header of
`src/styles.css`). With a native material behind the window (macOS vibrancy,
Windows 11 Mica) the window is translucent; under
`prefers-reduced-transparency` it is solid. Settings › Appearance › Transparency
sets the window-glass amount, and a native checkerboard keeps the browser mock
readable.

**Accent.** Runtime derivation lives in [`src/lib/theme.ts`](src/lib/theme.ts).
Seven presets:
Graphite (default; white in dark mode and `#111111` in light mode), Blue,
Indigo, Violet, Pink, Amber and Teal, each with exact per-mode values. A custom colour is adjusted to ≥ 4.5:1 text-on-accent and
≥ 3:1 against the surface. The public runtime names are `--accent`,
`--accent-2`, `--accent-hover`, `--accent-pressed`, `--accent-fg`,
`--accent-subtle`, `--accent-focus` and `--accent-subtle-fg`.

**Contrast.** Settings › Appearance › Contrast is a continuous 0–100 slider.
The interpolated roles (surface, border, primary/secondary/tertiary text) are
mixed in sRGB from Liquid Glass (0) to High Contrast Pro (100) and written to
`:root` as inline custom properties, so it works without `color-mix()`
support. Chart series, feedback hues, meter colours, shadows and layout are
not interpolated.

**Density.** Comfortable is the default; Compact shrinks `--nf-space-page`,
control heights and row heights without changing type roles, radii or layout.

**Type.** The system UI font (SF Pro) on macOS; Inter (text), Inter Tight
(display) and JetBrains Mono (brand) are bundled for Windows and Linux. Numbers
use tabular figures. Sizes come from the `--nf-type-*` roles in
`src/styles.css`.

**Colour.** Dark mode is true black (`#000000`) and light mode is pure white
(`#FFFFFF`); neutral surfaces, borders, shadows and text are untinted greys.
Glass surfaces and one highlight drive the active state. Data-viz colours are
fixed (`--nf-color-chart-series-*`) and never follow the accent, except the
correction curve. Green is live, amber is bypassed, blue is measuring, red is
danger. Status badges always include text.

**Components.**

- `AppShell` + `TabBar` — title bar, top tabs, signal strip, skip link and
  immersive mode for the full-window survey.
- `ProfileChip` + `ProfileManagerSheet` — in the main window the output menu: the
  outputs with their correction and EQ, then the profiles for the output in view.
  In the popover the profile of the playing output only. The sheet creates,
  renames and deletes profiles. The browser mock keeps the same in-memory list.
- `useOutputView` + `ViewedOutputNotice` — the window views one output while
  another may play. It follows the playing output until the user picks one, and
  the notice leads back. Viewing changes nothing you hear. Everything that
  measures live sound belongs to the playing output.
- `StatusBadge`, `VolumeKnob`, `MainSwitchControls`, `Meters`, `ResponseCurve`
  and `EqGraph` — status text, the master volume arc, the main switch
  with hold-to-bypass, input/output/headroom meters, and token-aware response
  charts. The main switch is named Neutrafi: off, or bypassed, the EQ is out of the
  sound too, and no profile changes the switch. Bypass never turns Neutrafi
  off; a 600 ms hold latches it and `Space` is the global bypass key. Every
  status text comes from `lib/switchStatus.ts` and every lit signal stage
  from `lib/signalStages.ts`, so all views agree.
- `HomePage` — current output and volume, the main switch, the output in view,
  setup checklist, room measurement summary, re-measure reminder and recent
  profile cards.
- `SoundPage` — the `User EQ` / `Target` views. `NotHeardNotice` says why the EQ
  or target is not heard, with the one button that brings it back. User EQ hosts
  the interactive graph, band inspector, graphic and parametric controls,
  preamp, APO import / export and the EQ library. Target hosts the room target
  cards, compare overlay, fine-tune controls, custom target editor with REW/CSV
  import and export, and saved targets.
- `CalibrateHub` + `CalibratePage` — hub with done, partly, empty, stale and
  draft states; full-window adaptive room survey (`RoomSurvey` and
  `pages/calibrate/steps/*`): Setup, Speakers, Levels, Area, Measure, Results,
  Target, Strength, Listen and Apply in four phases. It supports phone pairing
  and follow-along, wired-mic and phone live locating, auto-capture, refine,
  saved drafts, the microphone library, headphone import, IR/REW import and
  Verify. The survey is keyboard navigable and uses `SurveyPhases` for coarse
  progress.
- `CheckPage` — overview, Translation Check with up to four device cards,
  level-matched cycling and user-file transfer curves, and Compare with
  temporary mono, L/R solo, reference level and a local report preview.
- `AppsPage` — per-app attenuation and mute, ducking controls and DAW
  exclusions, with platform capability notes.
- `OutputsPage` — Devices, Routes & Compare and experimental Groups views with
  device rows, the correction, target and EQ of each output, route editing,
  sample-rate dialogs and group cards.
- `SettingsPage` — Appearance, General (including the Open at login switch),
  Shortcuts (recorded system-wide shortcuts plus the built-in keys), HUD, Remote
  devices, Plugin, Permissions, Privacy, Diagnostics and About panels, including
  the hardware check; all sections are implemented.
- `PairingQuestion` — asks whether to let in a phone that sent the typed code. The
  main window mounts it once, above every page and sheet.
- `OnboardingHost`, `OnboardingWizard`, `HomeSetupChecklist` — first-run setup
  and the resumable Home checklist.
- `/popover` (or `?view=popover`) renders the 360×520 tray console (360×560 on
  Windows) with live output, output format, profile, correction, safety,
  spectrum and next-step state. `OsdView` renders the volume OSD.

**Persistence.** Appearance, the re-measure reminder, launch at login, output
behavior, system-wide shortcuts, volume keys and app ducking and exclusions live
in the hand-editable `config.toml`
(`$XDG_CONFIG_HOME/neutrafi/config.toml` or `~/.config/neutrafi/config.toml` on
Linux and macOS, `%APPDATA%\neutrafi\config.toml` on Windows) and are read and
written through Tauri config commands; the browser mock keeps the same
preferences in memory. `neutrafi.appearance.v1` is only a first-paint cache;
the file is the truth. Appearance slider saves are trailing and debounced, and a
failed save shows its error beside the control that changed. Onboarding is stored under `neutrafi.onboarding.v1`;
survey drafts, recordings and refine records use the guarded local-storage
helpers. Profiles live in the Tauri app data directory (`profiles/<id>.json`),
and the sound of each output in `sound.json` next to them; the browser mock keeps the same documents in memory so
preview mode remains interactive. Every storage access is guarded with
try/catch.

**Verification.** Run `npm run typecheck`, `npm run lint`, `npm run
format:check`, `npm test`, `npm run build` and `npm run test:e2e` in `rust/ui`.
The Playwright suite includes axe serious/critical checks on the shell and
survey flows, and the same commands run in CI.
