//! Liquid Glass theme for the plugin editor.
//!
//! Values follow the desktop app's `rust/ui/src/lib/theme.ts`: dark and light
//! peers, a user-selectable accent from the seven Liquid Glass presets
//! (Graphite default), and a continuous 0–100 contrast slider that
//! interpolates text, border and surface tokens toward the High Contrast Pro
//! endpoint. egui has no backdrop blur, so the glass is drawn opaque: a
//! vertical gradient, a 1 px rim and a top highlight. The plugin is dark by
//! default (platform rule: plugins live in dark DAWs).
//!
//! The accent derivation contract is unchanged from the Daylight Studio
//! theme: choose white or ink-inverse for text on the accent, adjust the
//! accent until text-on-accent is at least 4.5:1, then ensure the accent is at
//! least 3:1 against the surface. Hover, pressed, focus and subtle tokens are
//! derived and re-checked from the adjusted accent. The accent drives the
//! result curve, switches and the knob arc; status colours never follow it.
#![allow(clippy::wildcard_imports)]

use nice_plug::prelude::Enum;
use serde::{Deserialize, Serialize};

use egui::Color32;
mod appearance;
mod color;
mod roles;

pub(crate) use appearance::*;
use color::*;
pub(crate) use roles::*;

#[cfg(test)]
mod tests;
