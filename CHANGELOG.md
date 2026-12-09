# Changelog

All notable changes to Neutrafi are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- First public alpha: system-wide EQ, headphone correction, room correction with the phone as the measurement microphone, profiles, the Monitor Correction plugin (CLAP, VST3, AUv2) and the phone companion. See the README for details.
- The profile chip shows how long ago a room profile was measured. Settings › General sets a re-measure reminder (off, 1, 3 or 6 months; 3 by default), and Home shows it when it falls due.
- A room target library for speaker correction: research and standards cards with their sources, Pro curves, two-curve compare, Bass and Treble fine-tune, Night and Dialogue add-ons and up to 16 saved targets. Choose it in the survey or switch it later on the Sound page without measuring again.
- A custom room target: start from a card, drag or add points, import a REW or CSV house curve and export it as REW text.
- Listen before applying: a level-matched Before/After compare on whatever is playing, and an optional five-round blind test.
- During a phone measurement the phone shows each survey step and can answer it: confirm the setup, choose the area, skip or stop, remove spots, pick the target and strength, compare and run the blind test.

### Changed

- Speaker calibration is one flow for everyone instead of Quick or Detailed. You choose "Just my seat" or "Whole sofa", can stop after 5 spots and measure up to 15, and pick a correction strength (Gentle, Normal or Strong). Unfinished surveys from the old flow resume where their step still exists.
- Apply saves, turns on and checks the new filter at your seat by itself. If it measures worse than your previous filter, the previous one is kept unless you choose the new one, and All set shows the re-measure reminder before the survey closes.
- Room measurements with the phone play a short click before and after each sweep. The desktop uses the clicks to measure and undo the phone's clock drift, and shows no drift warning when the clicks corrected it.

### Fixed

- Room correction no longer adds the headphone 3 kHz ear-gain bump to speaker targets.
- The Monitor Correction plugin no longer applies a speaker profile's target twice.
- Android phones record measurements from the unprocessed microphone source when the phone offers it.
- The phone's Calibrate screen shows the real microphone permission instead of "Demo capture".
