# Changelog

All notable changes to Neutrafi are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- First public alpha: system-wide EQ, headphone correction, room correction with the phone as the measurement microphone, profiles, the Monitor Correction plugin (CLAP, VST3, AUv2) and the phone companion. See the README for details.
- The profile chip shows how long ago a room profile was measured. Settings › General sets a re-measure reminder (off, 1, 3 or 6 months; 3 by default), and Home shows it when it falls due.

### Changed

- Speaker calibration is one flow for everyone instead of Quick or Detailed. You choose "Just my seat" or "Whole sofa", can stop after 5 spots and measure up to 15, and pick a correction strength (Gentle, Normal or Strong). Unfinished surveys from the old flow resume where their step still exists.
- Room measurements with the phone play a short click before and after each sweep. The desktop uses the clicks to measure and undo the phone's clock drift, and shows no drift warning when the clicks corrected it.

### Fixed

- Room correction no longer adds the headphone 3 kHz ear-gain bump to speaker targets.
- The Monitor Correction plugin no longer applies a speaker profile's target twice.
- Android phones record measurements from the unprocessed microphone source when the phone offers it.
- The phone's Calibrate screen shows the real microphone permission instead of "Demo capture".
