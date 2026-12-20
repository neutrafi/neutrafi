//! The file Neutrafi owns in the sound server's config folder: one ALSA rule
//! per output. WirePlumber 0.5 reads SPA-JSON fragments; 0.4 reads Lua.
//!
//! Each rule keeps its values in a `neutrafi-rule` marker comment, so a read
//! rebuilds the rules exactly. A file that differs from what Neutrafi would
//! write is refused: someone edited it by hand, and it is not overwritten.

use serde::{Deserialize, Serialize};

use super::pw_format::WRITABLE_FORMATS;

const MARKER: &str = "neutrafi-rule ";

/// The config format of one WirePlumber major version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// WirePlumber 0.5: `wireplumber.conf.d/90-neutrafi-format.conf`.
    Conf05,
    /// WirePlumber 0.4: `main.lua.d/51-neutrafi-format.lua`.
    Lua04,
}

impl Layout {
    /// The folder under the WirePlumber config folder.
    pub(super) fn dir(self) -> &'static str {
        match self {
            Layout::Conf05 => "wireplumber.conf.d",
            Layout::Lua04 => "main.lua.d",
        }
    }

    pub(super) fn file_name(self) -> &'static str {
        match self {
            Layout::Conf05 => "90-neutrafi-format.conf",
            Layout::Lua04 => "51-neutrafi-format.lua",
        }
    }

    fn comment(self) -> &'static str {
        match self {
            Layout::Conf05 => "#",
            Layout::Lua04 => "--",
        }
    }
}

/// The format Neutrafi sets on one ALSA output. `None` means the system's
/// own choice for that value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Rule {
    pub(super) node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) rate: Option<u32>,
    /// The PipeWire sample format name, one of [`WRITABLE_FORMATS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) format: Option<String>,
    /// `api.alsa.period-size` in frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) period: Option<u32>,
    /// The rates the output offered before Neutrafi's first rule for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) offered_rates: Option<Vec<u32>>,
    /// The format names the output offered before Neutrafi's first rule for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) offered_formats: Option<Vec<String>>,
}

impl Rule {
    fn is_empty(&self) -> bool {
        self.rate.is_none() && self.format.is_none() && self.period.is_none()
    }
}

/// Node names are PulseAudio sink names: letters, digits, `.`, `_` and `-`.
/// Only those are written, so no value needs escaping.
pub(super) fn valid_node(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Applies `edit` to the rule of `node`, creating it when needed, and drops it
/// when no value is left. Other rules keep their order.
pub(super) fn update(
    mut rules: Vec<Rule>,
    node: &str,
    edit: impl FnOnce(&mut Rule),
) -> Result<Vec<Rule>, String> {
    if !valid_node(node) {
        return Err(format!("`{node}` is not a sound server device name"));
    }
    let position = rules.iter().position(|rule| rule.node == node);
    let mut rule = match position {
        Some(index) => rules.remove(index),
        None => Rule {
            node: node.to_string(),
            rate: None,
            format: None,
            period: None,
            offered_rates: None,
            offered_formats: None,
        },
    };
    edit(&mut rule);
    if !rule.is_empty() {
        match position {
            Some(index) => rules.insert(index, rule),
            None => rules.push(rule),
        }
    }
    Ok(rules)
}

/// The whole file for `rules`. Empty when there are no rules: the caller then
/// removes the file.
pub(super) fn render(layout: Layout, rules: &[Rule]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let comment = layout.comment();
    let mut text = format!(
        "{comment} Written by Neutrafi. Delete this file and restart WirePlumber to undo.\n"
    );
    match layout {
        Layout::Conf05 => {
            text.push_str("monitor.alsa.rules = [\n");
            let blocks: Vec<String> = rules
                .iter()
                .map(|rule| {
                    let mut block = marker(layout, rule);
                    block.push_str(&conf_block(rule));
                    block
                })
                .collect();
            text.push_str(&blocks.join(",\n"));
            text.push_str("\n]\n");
        }
        Layout::Lua04 => {
            for rule in rules {
                text.push_str(&marker(layout, rule));
                text.push_str(&lua_block(rule));
            }
        }
    }
    text
}

fn marker(layout: Layout, rule: &Rule) -> String {
    let json = serde_json::to_string(rule).unwrap_or_default();
    format!("{} {MARKER}{json}\n", layout.comment())
}

/// A WirePlumber 0.5 regex for the node and its duplicate suffix. SPA-JSON
/// decodes `\\` to `\`, so the file holds doubled backslashes.
fn conf_pattern(node: &str) -> String {
    format!("~^{}(\\\\.[0-9]+)?$", node.replace('.', "\\\\."))
}

fn conf_block(rule: &Rule) -> String {
    let mut props = String::new();
    if let Some(rate) = rule.rate {
        props.push_str(&format!("        audio.rate = {rate}\n"));
    }
    if let Some(format) = &rule.format {
        props.push_str(&format!("        audio.format = \"{format}\"\n"));
    }
    if let Some(period) = rule.period {
        props.push_str(&format!("        api.alsa.period-size = {period}\n"));
    }
    format!(
        "  {{\n    matches = [\n      {{ node.name = \"{}\" }}\n    ]\n    actions = {{\n      update-props = {{\n{props}      }}\n    }}\n  }}",
        conf_pattern(&rule.node)
    )
}

fn lua_block(rule: &Rule) -> String {
    let mut props = String::new();
    if let Some(rate) = rule.rate {
        props.push_str(&format!("    [\"audio.rate\"] = {rate},\n"));
    }
    if let Some(format) = &rule.format {
        props.push_str(&format!("    [\"audio.format\"] = \"{format}\",\n"));
    }
    if let Some(period) = rule.period {
        props.push_str(&format!("    [\"api.alsa.period-size\"] = {period},\n"));
    }
    // The node itself, or its duplicate `name.N`: "equals" and "matches" are
    // separate groups, so either one matches.
    let node = &rule.node;
    format!(
        "table.insert(alsa_monitor.rules, {{\n  matches = {{\n    {{ {{ \"node.name\", \"equals\", \"{node}\" }} }},\n    {{ {{ \"node.name\", \"matches\", \"{node}.*\" }} }},\n  }},\n  apply_properties = {{\n{props}  }},\n}})\n"
    )
}

/// The rules in a file Neutrafi wrote. A file that is not exactly what
/// [`render`] writes for its rules is refused, so a hand edit is never lost.
pub(super) fn parse(layout: Layout, text: &str) -> Result<Vec<Rule>, String> {
    let prefix = format!("{} {MARKER}", layout.comment());
    let mut rules = Vec::new();
    for line in text.lines() {
        if let Some(json) = line.strip_prefix(&prefix) {
            let rule: Rule = serde_json::from_str(json)
                .map_err(|_| "a rule in it is not one Neutrafi wrote".to_string())?;
            let names = rule
                .format
                .iter()
                .chain(rule.offered_formats.iter().flatten());
            if names
                .into_iter()
                .any(|name| !WRITABLE_FORMATS.contains(&name.as_str()))
            {
                return Err("a rule in it names a format Neutrafi does not write".to_string());
            }
            rules.push(rule);
        }
    }
    if render(layout, &rules) != text {
        return Err("it was edited by hand".to_string());
    }
    Ok(rules)
}

#[cfg(test)]
#[path = "tests/format_config.rs"]
mod tests;
