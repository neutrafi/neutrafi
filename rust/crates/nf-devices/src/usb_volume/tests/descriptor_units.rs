//! Unit record shapes the topology walk accepts or drops, and UAC1 feature
//! units without volume control entries.

use super::super::descriptor::{feature_unit, parse_unit, pinned, terminal_type, UnitKind};

/// (unit id, kind, sources) of a parsed unit.
type Parsed = (u8, UnitKind, Vec<u8>);

#[test]
fn short_unit_records_are_dropped_or_stay_empty() {
    // (record, expected id, kind, sources)
    let table: [(&[u8], Option<Parsed>); 8] = [
        // Input terminal needs bTerminalID at [3].
        (&[3, 0x24, 0x02, 9], Some((9, UnitKind::Input, vec![]))),
        (&[3, 0x24, 0x02], None),
        // Clock source has no pins; it needs [3] for the ID.
        (&[4, 0x24, 0x0A, 5], Some((5, UnitKind::Other, vec![]))),
        (&[3, 0x24, 0x0A], None),
        // Clock multiplier: source at [4] when present, otherwise none.
        (&[5, 0x24, 0x0C, 6, 2], Some((6, UnitKind::Other, vec![2]))),
        (&[4, 0x24, 0x0D, 7], Some((7, UnitKind::Other, vec![]))),
        (&[3, 0x24, 0x0C], None),
        // Unknown unit subtype.
        (&[5, 0x24, 0x7F, 1, 2], None),
    ];
    for (record, expected) in table {
        let unit = parse_unit(record, false).map(|u| (u.id, u.kind, u.sources));
        assert_eq!(unit, expected, "{record:02x?}");
    }
}

#[test]
fn terminal_type_needs_six_bytes() {
    assert_eq!(terminal_type(&[6, 0x24, 0x03, 4, 0x01, 0x03]), Some(0x0301));
    assert_eq!(terminal_type(&[5, 0x24, 0x03, 4, 0x01]), None);
    assert_eq!(terminal_type(&[]), None);
}

#[test]
fn pinned_units_need_four_bytes_and_clip_sources_to_the_record() {
    assert_eq!(pinned(&[3, 0x24, 0x04]), None);
    assert_eq!(pinned(&[4, 0x24, 0x04, 8]), Some((8, vec![])));
    // Two pins declared, one present: the sources that fit are kept.
    assert_eq!(pinned(&[6, 0x24, 0x04, 8, 2, 1]), Some((8, vec![])));
    assert_eq!(pinned(&[7, 0x24, 0x04, 8, 2, 1, 3]), Some((8, vec![1, 3])));
}

#[test]
fn uac1_feature_unit_without_control_size_has_no_volume() {
    // bControlSize 0: no per-channel entries, so no master or channel volume.
    let unit = feature_unit(&[7, 0x24, 0x06, 3, 4, 0, 0x03], false);
    assert_eq!(unit.id, 3);
    assert_eq!(unit.sources, vec![4]);
    assert!(!unit.master_volume);
    assert!(unit.channel_volumes.is_empty());
    assert_eq!(unit.kind, UnitKind::Feature);
}
