# Neutrafi — interface system

**Direction:** Daylight Studio (design system direction B). Source of truth:
[`DESIGN_SYSTEM.md`](../../design/system/DESIGN_SYSTEM.md) and
[`DECISIONS.md`](../../project notes).

**Surface:** one top-tab application shell. There is no sidebar. The shell is
`Home · Calibrate · Sound · Check · Apps · Outputs · Settings`; a 28 px signal
strip under the tabs reports `Apps › Correction › Tone › Safety › Output`. The
title bar carries the app mark, page title, profile chip, status badge and
settings gear. `⌘1…7` / `Ctrl+1…7` switch tabs; the tablist is a roving-tabindex
ARIA tablist.

**Modes.** Light and dark are authored peers and follow
`prefers-color-scheme` when the preference is `system`. The preference is stored
as `data-theme="system|light|dark"`; `data-mode="light|dark"` is the resolved
value used by CSS. The full Daylight Studio token set lives in
[`src/styles.css`](src/styles.css), mirrored from `design/system/tokens.css`
with IBM Plex substituted for Inter/Geist Mono (the bundled families).

**Accent.** Runtime derivation lives in [`src/lib/theme.ts`](src/lib/theme.ts):
`deriveAccent()` ports the design-system algorithm and guarantees ≥ 4.5:1
text-on-accent and ≥ 3:1 accent-vs-surface. Eight presets come from
`_ui.mjs` (`#1E5AC8` default, amber, coral, teal, cyan, terracotta, signal
green, violet); a custom hex is accepted and auto-adjusted. The public runtime
names are `--accent`, `--accent-hover`, `--accent-pressed`, `--accent-fg`,
`--accent-subtle`, plus `--accent-focus` and `--accent-subtle-fg`.

**Contrast.** Settings › Appearance › Contrast is a continuous 0–100 slider.
The interpolated roles (surface, border, primary/secondary/tertiary text) are
mixed in sRGB from Daylight Studio (0) to High Contrast Pro / dirI (100) and
written to `:root` as inline custom properties, so it works without
`color-mix()` support. Chart series, feedback hues, meter colours, shadows and
layout are not interpolated.

**Density.** Comfortable is the default; Compact shrinks `--nf-space-page`,
control heights and row heights without changing type roles, radii or layout.

**Type.** IBM Plex Sans Variable for UI and IBM Plex Mono for data, rates,
frequencies, gain, percentages and keyboard hints. Numbers use tabular figures.
Sizes follow the design roles: 28 px page title, 17 px card title, 13 px body,
11 px meta, 9–10 px mono metadata.

**Colour.** Paper/graphite surfaces and one accent for action. Data-viz colours
are fixed (`--nf-color-chart-series-*`) and never follow the accent. Green is
live, cyan is measuring, violet is uncertainty, red is danger. Status badges
always include text (`Corrected`, `Bypassed`, `Correction off`).

**Components.**

- `AppShell` + `TabBar` — title bar, top tabs, signal strip, skip link.
- `ProfileChip` — the active profile from `profile_list`, with a seeded
  Studio room and Flat on a fresh install; imported headphone profiles are
  added through Calibrate. The browser mock keeps the same in-memory list.
- `StatusBadge` — live/bypassed/danger text badges.
- `VolumeKnob` — SVG arc, ticks, pointer, editable numeric readout; arrows ±1,
  PageUp/Down ±5, Home/End, digit typing; `role="slider"` with
  `aria-valuenow`/`aria-valuetext` and a circular focus ring.
- `CorrectionControls` — persistent Correction switch plus momentary
  hold-to-bypass. **Bypass never turns Correction off**; a 600 ms hold latches
  and the status badge reads `Bypassed`. `Space` is the global bypass key.
- `ResponseCurve` — token-aware canvas chart (measured, target, corrected) with
  log frequency, fixed series colours, legend and bypass/off overlays.
- `HeadroomMeter` / `StereoMeter` — numeric and role="meter" readouts.
- `SettingsPage` — Appearance is implemented; General, Shortcuts, HUD,
  Permissions, Privacy, Diagnostics and About are stubs that point at the
  design. Apps and Outputs remain clean placeholder pages.
- `CalibratePage` — hub with done/partly/empty/stale states and the full-window
  11-step room survey (mock `SurveyEngine`), microphone library and text-file
  parser, IR/REW import, verification hub, and the `/calibrate/headphones`
  route. That route is the real import flow: file picker, model name,
  line-numbered import errors, imported-correction preview and **Save as
  profile** (written to the profile store and selected in the profile chip).
  The target page sends slider values to `target_sample` and saves them to the
  active profile's `tone.target`.
- `CheckPage` — overview, Translation Check with up to four device cards and
  level-matched cycling, and Compare with temporary mono, L/R solo, reference
  level and a local report preview.
- `/popover` (or `?view=popover`) renders the 360×520 dense console with the
  knob, stereo meter, correction/bypass, safety, bass/tilt, mini spectrum,
  next-step strip and signal mini-row. It uses mock data for later use as the
  menu-bar window.

**Persistence.** Appearance is stored under
`neutrafi.appearance.v1`; localStorage access is guarded with try/catch so a
disabled store never breaks the app. Profiles live in the Tauri app data
directory (`profiles/<id>.json` plus `active.json`); the browser mock keeps the
same documents in memory so preview mode remains interactive.

**Verification.** `npm run typecheck`, `npm run lint`, `npm run format:check`,
`npm test` (80 unit tests), `npm run build`, `npm run test:e2e` (26 Playwright
flows, including axe serious/critical checks on Home, Settings, Calibrate and
Check).
