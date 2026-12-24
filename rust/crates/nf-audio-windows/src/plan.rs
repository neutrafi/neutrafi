//! Pure planner. From one output's FxProperties values it decides what the
//! maker had (for the backup and status) and which values setup writes and
//! deletes. Nothing here touches the registry, so it is tested on every OS.

use crate::ids::{
    self, index, DEFAULT_PROCESSING_MODE, ENDPOINT_EFFECT_CLSID, MODE_HOST_CLSID,
    STREAM_HOST_CLSID, ZERO_GUID,
};
use crate::value::{find, RegData, RegValue};
use serde::Serialize;

/// Which kinds of the maker's effects one output had.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct MakerEffects {
    pub stream: bool,
    pub mode: bool,
    pub endpoint: bool,
    pub offload: bool,
}

impl MakerEffects {
    pub fn any(self) -> bool {
        self.stream || self.mode || self.endpoint || self.offload
    }

    /// Short names for the status line, in pipeline order.
    pub fn names(self) -> Vec<&'static str> {
        [
            (self.stream, "stream"),
            (self.mode, "mode"),
            (self.endpoint, "endpoint"),
            (self.offload, "offload"),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
    }
}

/// What setup does to one output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub maker: MakerEffects,
    /// Values to write, in order. Each replaces the value of the same name.
    pub writes: Vec<RegValue>,
    /// Names of the maker's single-value, legacy and offload values to delete.
    pub deletes: Vec<String>,
}

pub fn maker_effects(values: &[RegValue]) -> MakerEffects {
    let named = |indices: &[u32]| {
        indices.iter().any(|&index| {
            find(values, &ids::effect_value(index)).is_some_and(RegValue::names_effect)
        })
    };
    MakerEffects {
        stream: named(&[
            index::COMPOSITE_STREAM,
            index::SINGLE_STREAM,
            index::LEGACY_STREAM,
        ]),
        mode: named(&[
            index::COMPOSITE_MODE,
            index::SINGLE_MODE,
            index::LEGACY_MODE,
        ]),
        endpoint: named(&[index::COMPOSITE_ENDPOINT, index::SINGLE_ENDPOINT]),
        offload: named(&[index::OFFLOAD_FIRST, index::OFFLOAD_SECOND]),
    }
}

/// Plans setup for one output. `values` is the output's original snapshot, from
/// the backup when there is one, so a second run plans the same writes.
pub fn plan_setup(values: &[RegValue]) -> Plan {
    let maker = maker_effects(values);
    let mut writes = Vec::new();
    if maker.stream {
        writes.push(composite(index::COMPOSITE_STREAM, &[STREAM_HOST_CLSID]));
        writes.push(mode_key(index::SINGLE_STREAM));
    }
    if maker.mode {
        writes.push(composite(index::COMPOSITE_MODE, &[MODE_HOST_CLSID]));
        writes.push(mode_key(index::SINGLE_MODE));
    }
    writes.push(composite(
        index::COMPOSITE_ENDPOINT,
        &[ENDPOINT_EFFECT_CLSID],
    ));
    writes.push(mode_key(index::SINGLE_ENDPOINT));
    if find(values, &ids::effect_value(index::ZERO)).is_none() {
        writes.push(RegValue::string(ids::effect_value(index::ZERO), ZERO_GUID));
    }

    let single_and_legacy = [
        index::LEGACY_STREAM,
        index::LEGACY_MODE,
        index::SINGLE_STREAM,
        index::SINGLE_MODE,
        index::SINGLE_ENDPOINT,
        index::OFFLOAD_FIRST,
        index::OFFLOAD_SECOND,
    ];
    let deletes = single_and_legacy
        .iter()
        .filter_map(|&index| {
            find(values, &ids::effect_value(index)).map(|value| value.name.clone())
        })
        .collect();

    Plan {
        maker,
        writes,
        deletes,
    }
}

/// True when the output's endpoint list names our effect: the output is set up.
pub fn names_our_endpoint(values: &[RegValue]) -> bool {
    find(values, &ids::effect_value(index::COMPOSITE_ENDPOINT)).is_some_and(|value| {
        matches!(&value.data, RegData::MultiString(items)
            if items.iter().any(|item| item.eq_ignore_ascii_case(ENDPOINT_EFFECT_CLSID)))
    })
}

/// True when the user turned the endpoint's audio enhancements off, see [`ids::DISABLE_EFFECTS`].
pub fn enhancements_off(values: &[RegValue]) -> bool {
    find(values, ids::DISABLE_EFFECTS)
        .is_some_and(|value| matches!(value.data, RegData::Dword(off) if off != 0))
}

/// True when something other than setup changed the effect lists after `original` was
/// backed up, as a driver update does. After an interrupted setup or removal each value is
/// still either the original or ours, and no composite list is missing.
pub fn replaced_since(original: &[RegValue], live: &[RegValue]) -> bool {
    if names_our_endpoint(live) {
        return false;
    }
    let ours = plan_setup(original).writes;
    let foreign = |index: u32| {
        let name = ids::effect_value(index);
        let data = |values| find(values, &name).map(|value| &value.data);
        data(live).is_some_and(|now| data(original) != Some(now) && data(&ours) != Some(now))
    };
    let missing = |index: &u32| {
        let name = ids::effect_value(*index);
        find(original, &name).is_some() && find(live, &name).is_none()
    };
    (index::LEGACY_STREAM..=index::OFFLOAD_SECOND).any(foreign)
        || [
            index::COMPOSITE_STREAM,
            index::COMPOSITE_MODE,
            index::COMPOSITE_ENDPOINT,
        ]
        .iter()
        .any(missing)
}

/// Whether this is the user's audio enhancements switch, see [`ids::DISABLE_EFFECTS`].
pub fn is_switch(value: &RegValue) -> bool {
    value.name.eq_ignore_ascii_case(ids::DISABLE_EFFECTS)
}

/// The values of a key that setup created which something else put there: not setup, and not
/// the audio enhancements switch, which Windows shows only because our effect is there.
pub fn added_by_others(live: &[RegValue]) -> Vec<RegValue> {
    let ours = plan_setup(&[]).writes;
    let mut others = stripped(live);
    others.retain(|value| !is_switch(value) && !ours.contains(value));
    others
}

/// `values` without our effects, as `plan_strip` leaves them.
pub fn stripped(values: &[RegValue]) -> Vec<RegValue> {
    let plan = plan_strip(values);
    values
        .iter()
        .filter(|value| find(&plan.writes, &value.name).is_none())
        .filter(|value| {
            !plan
                .deletes
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&value.name))
        })
        .chain(&plan.writes)
        .cloned()
        .collect()
}

/// Plans taking our effects out of an output whose original values are gone. Values that
/// name no effect of ours stay as they are.
pub fn plan_strip(values: &[RegValue]) -> Plan {
    let mut plan = Plan {
        maker: maker_effects(values),
        writes: Vec::new(),
        deletes: Vec::new(),
    };
    for (list, mode) in [
        (index::COMPOSITE_STREAM, index::SINGLE_STREAM),
        (index::COMPOSITE_MODE, index::SINGLE_MODE),
        (index::COMPOSITE_ENDPOINT, index::SINGLE_ENDPOINT),
    ] {
        let name = ids::effect_value(list);
        let Some(RegData::MultiString(items)) = find(values, &name).map(|value| &value.data) else {
            continue;
        };
        let others: Vec<&str> = items
            .iter()
            .map(String::as_str)
            .filter(|item| !is_ours(item))
            .collect();
        if others.len() == items.len() {
            continue;
        }
        if others.is_empty() {
            plan.deletes.extend([name, ids::mode_value(mode)]);
        } else {
            plan.writes.push(RegValue::multi(name, &others));
        }
    }
    plan
}

fn is_ours(clsid: &str) -> bool {
    ids::EFFECT_CLSIDS
        .iter()
        .any(|(ours, _)| ours.eq_ignore_ascii_case(clsid))
}

fn composite(index: u32, clsids: &[&str]) -> RegValue {
    RegValue::multi(ids::effect_value(index), clsids)
}

/// Processing mode for the list at the same position: 5 stream, 6 mode, 7 endpoint.
fn mode_key(index: u32) -> RegValue {
    RegValue::multi(ids::mode_value(index), &[DEFAULT_PROCESSING_MODE])
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
