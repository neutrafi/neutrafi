//! `status`: what the effect did to each output. Needs no administrator rights
//! and changes nothing.

use crate::backup::BackupFile;
use crate::error::Result;
use crate::host::Host;
use crate::ids::{self, EffectPaths};
use crate::plan::{maker_effects, MakerEffects};
use crate::value::{find, RegData, RegValue};
use serde::Serialize;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusReport {
    pub outputs: Vec<OutputStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputStatus {
    pub id: String,
    pub name: String,
    pub state: &'static str,
    /// True when the output's endpoint list names our endpoint effect.
    pub set_up: bool,
    /// True when a backup exists, so restore can return the maker's effects.
    pub backup: bool,
    /// The maker's effects, from the backup when there is one, else from the live values.
    pub maker: MakerEffects,
}

pub fn status<H: Host>(host: &H, paths: &EffectPaths) -> Result<StatusReport> {
    let mut outputs = Vec::new();
    for output in host.render_outputs()? {
        let Some(guid) = ids::render_guid(&output.id) else {
            continue;
        };
        let live = host.read_values(&ids::fx_key(guid))?;
        let backup_path = paths.backup_file(guid);
        let backup = if host.exists(&backup_path)? {
            let text = host.read_text(&backup_path)?;
            Some(BackupFile::parse(&backup_path, &text)?)
        } else {
            None
        };
        let source = match &backup {
            Some(backup) => backup.values.clone(),
            None => live.clone().unwrap_or_default(),
        };
        outputs.push(OutputStatus {
            id: output.id.clone(),
            name: output.name.clone(),
            state: output.state.name(),
            set_up: live.as_deref().is_some_and(names_our_endpoint),
            backup: backup.is_some(),
            maker: maker_effects(&source),
        });
    }
    Ok(StatusReport { outputs })
}

fn names_our_endpoint(values: &[RegValue]) -> bool {
    find(values, &ids::effect_value(ids::index::COMPOSITE_ENDPOINT)).is_some_and(|value| {
        matches!(&value.data, RegData::MultiString(items)
            if items.iter().any(|item| item.eq_ignore_ascii_case(ids::ENDPOINT_EFFECT_CLSID)))
    })
}

/// One line per output, for people reading the terminal.
pub fn render_text(report: &StatusReport) -> String {
    if report.outputs.is_empty() {
        return "Windows effect: no render outputs found.".to_string();
    }
    let mut text = String::new();
    for output in &report.outputs {
        let maker = output.maker.names();
        let maker_text = if maker.is_empty() {
            "none".to_string()
        } else {
            maker.join(", ")
        };
        let _ = writeln!(
            text,
            "{} {} [{}]: set up {}, backup {}, maker effects: {}",
            output.id,
            output.name,
            output.state,
            yes_no(output.set_up),
            yes_no(output.backup),
            maker_text,
        );
    }
    text
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}
