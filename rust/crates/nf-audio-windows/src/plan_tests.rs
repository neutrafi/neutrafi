use super::*;
use crate::value::RegData;

const DEFAULT_MODE_LIST: &[&str] = &[DEFAULT_PROCESSING_MODE];

/// The Realtek output from the lab backup: composite lists 13/14/15, offload 19/20, mode keys 5/6/7.
fn realtek_values() -> Vec<RegValue> {
    let multi = |name: &str, items: &[&str]| RegValue::multi(name, items);
    vec![
        RegValue::dword("{0f8412d3-dc5c-4db3-b174-dc47a859435c},0", 1),
        RegValue {
            name: "{9c119480-ddc2-4954-a150-5bd240d454ad},7".into(),
            data: RegData::Binary(vec![0x0b, 0, 0, 0]),
        },
        RegValue::string(ids::effect_value(0), ZERO_GUID),
        multi(
            &ids::effect_value(13),
            &["{905069CC-CF0D-4EAD-B7D7-FBC5A9E38BD5}"],
        ),
        multi(
            &ids::effect_value(14),
            &[
                "{90609662-991C-4873-BA68-8FF2D57B230B}",
                "{2A6CD79F-47E8-4ABC-822B-3D301078976A}",
            ],
        ),
        multi(
            &ids::effect_value(15),
            &[
                "{8F3540DF-18B0-4943-B916-D4A79801587D}",
                "{90705486-CFCC-4D2F-9671-B62846279A2C}",
                "{0BDC9AB6-78ED-11DC-8314-0800200C9A66}",
            ],
        ),
        multi(
            &ids::effect_value(19),
            &["{90B02B1F-018F-47E5-B581-27DDE5EABBCC}"],
        ),
        multi(
            &ids::effect_value(20),
            &[
                "{90C0662B-E145-49D8-A0C1-670D079442BE}",
                "{8F3540DF-18B0-4943-B916-D4A79801587D}",
            ],
        ),
        multi(&ids::mode_value(11), &[DEFAULT_PROCESSING_MODE]),
        multi(&ids::mode_value(12), &[DEFAULT_PROCESSING_MODE]),
        multi(&ids::mode_value(5), &[DEFAULT_PROCESSING_MODE]),
        multi(
            &ids::mode_value(6),
            &[
                DEFAULT_PROCESSING_MODE,
                "{4780004E-7133-41D8-8C74-660DADD2C0EE}",
            ],
        ),
        multi(&ids::mode_value(7), &[DEFAULT_PROCESSING_MODE]),
    ]
}

fn write_named<'a>(plan: &'a Plan, name: &str) -> Option<&'a RegValue> {
    plan.writes.iter().find(|value| value.name == name)
}

#[test]
fn realtek_output_gets_all_three_lists_and_drops_offload() {
    let plan = plan_setup(&realtek_values());
    assert_eq!(
        plan.maker,
        MakerEffects {
            stream: true,
            mode: true,
            endpoint: true,
            offload: true
        }
    );
    assert_eq!(
        write_named(&plan, &ids::effect_value(15)).map(|value| &value.data),
        Some(&RegData::MultiString(vec![
            ENDPOINT_EFFECT_CLSID.to_string()
        ]))
    );
    assert_eq!(
        write_named(&plan, &ids::effect_value(13)).map(|value| &value.data),
        Some(&RegData::MultiString(vec![STREAM_HOST_CLSID.to_string()]))
    );
    assert_eq!(
        write_named(&plan, &ids::effect_value(14)).map(|value| &value.data),
        Some(&RegData::MultiString(vec![MODE_HOST_CLSID.to_string()]))
    );
    for mode in [5, 6, 7] {
        assert_eq!(
            write_named(&plan, &ids::mode_value(mode)).map(|value| &value.data),
            Some(&RegData::MultiString(
                DEFAULT_MODE_LIST
                    .iter()
                    .map(|item| item.to_string())
                    .collect()
            ))
        );
    }
    // The all-zeros value is already there, so it is not written again.
    assert!(write_named(&plan, &ids::effect_value(0)).is_none());
    assert_eq!(
        plan.deletes,
        vec![ids::effect_value(19), ids::effect_value(20)]
    );
}

#[test]
fn usb_output_without_values_gets_only_the_endpoint_list() {
    let plan = plan_setup(&[]);
    assert_eq!(plan.maker, MakerEffects::default());
    let names: Vec<&str> = plan
        .writes
        .iter()
        .map(|value| value.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            ids::effect_value(15).as_str(),
            ids::mode_value(7).as_str(),
            ids::effect_value(0).as_str(),
        ]
    );
    assert!(plan.deletes.is_empty());
    assert_eq!(
        write_named(&plan, &ids::effect_value(0)).map(|value| &value.data),
        Some(&RegData::String(ZERO_GUID.to_string()))
    );
}

#[test]
fn single_value_stream_and_endpoint_are_converted_to_composite_lists() {
    let values = [
        RegValue::string(ids::effect_value(5), "{1111}"),
        RegValue::string(ids::effect_value(7), "{2222}"),
    ];
    let plan = plan_setup(&values);
    assert_eq!(
        plan.maker,
        MakerEffects {
            stream: true,
            mode: false,
            endpoint: true,
            offload: false
        }
    );
    assert!(write_named(&plan, &ids::effect_value(13)).is_some());
    assert!(write_named(&plan, &ids::effect_value(14)).is_none());
    assert!(write_named(&plan, &ids::mode_value(5)).is_some());
    assert!(write_named(&plan, &ids::mode_value(6)).is_none());
    assert!(write_named(&plan, &ids::mode_value(7)).is_some());
    assert_eq!(
        plan.deletes,
        vec![ids::effect_value(5), ids::effect_value(7)]
    );
}

#[test]
fn empty_lists_are_not_effects() {
    let values = [
        RegValue::multi(ids::effect_value(13), &[]),
        RegValue::multi(ids::effect_value(14), &[" "]),
    ];
    let plan = plan_setup(&values);
    assert_eq!(plan.maker, MakerEffects::default());
    assert!(write_named(&plan, &ids::effect_value(13)).is_none());
    assert!(write_named(&plan, &ids::effect_value(14)).is_none());
}

#[test]
fn names_are_matched_without_regard_to_case() {
    let values = [RegValue::string(
        ids::effect_value(5).to_uppercase(),
        "{1111}",
    )];
    let plan = plan_setup(&values);
    assert!(plan.maker.stream);
    assert_eq!(plan.deletes.len(), 1);
}

#[test]
fn maker_names_list_in_pipeline_order() {
    let maker = MakerEffects {
        stream: false,
        mode: true,
        endpoint: true,
        offload: false,
    };
    assert_eq!(maker.names(), vec!["mode", "endpoint"]);
    assert!(!MakerEffects::default().any());
}
