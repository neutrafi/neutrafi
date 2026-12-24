use super::control::{pace, range_request, ControlSession};
use super::select::resolve;
use super::tests::*;
use super::*;
use nf_test_support::env_cases;
use proptest::prelude::*;

#[test]
fn uac_requests_pack_selector_channel_entity_and_interface() {
    let node = UacNode {
        entity: 0x36,
        selector: 0x12,
        channels: vec![0],
        interface: 0,
        uac2: true,
        scale: Scale::VendorLinear,
    };
    let set = node.request(0, true);
    assert_eq!(
        (
            set.bm_request_type,
            set.b_request,
            set.w_value,
            set.w_index,
            set.w_length
        ),
        (0x21, 0x01, 0x1200, 0x3600, 2)
    );
    let get = node.request(0, false);
    assert_eq!((get.bm_request_type, get.b_request), (0xA1, 0x01));
    // UAC1 GET_CUR is 0x81; SET_CUR stays 0x01.
    let uac1 = UacNode {
        uac2: false,
        entity: 0x0A,
        selector: FU_VOLUME_SELECTOR,
        interface: 2,
        ..node
    };
    assert_eq!(uac1.request(2, false).b_request, 0x81);
    assert_eq!(uac1.request(2, true).b_request, 0x01);
    assert_eq!(uac1.request(2, true).w_value, 0x0202);
    assert_eq!(uac1.request(2, true).w_index, 0x0A02);
    let range = range_request(0x0C, 0x02, 1, 0);
    assert_eq!((range.bm_request_type, range.b_request), (0xA1, 0x02));
    assert_eq!(range.w_value, 0x0201);
}

#[test]
fn taper_matches_the_reference_slider_and_never_exceeds_0_db() {
    assert_eq!(level_to_db(0.0, -128.0), -128.0);
    assert_eq!(level_to_db(1.0, -128.0), 0.0);
    assert_eq!(level_to_db(4.0, -128.0), 0.0);
    // -128 + 128 * sqrt(0.25) = -64.
    assert!((level_to_db(0.25, -128.0) + 64.0).abs() < 1e-9);
    assert!((level_to_db(0.5, -96.0) + 28.118).abs() < 0.001);
    assert_eq!(db_to_level(-128.0, -128.0), 0.0);
    assert_eq!(db_to_level(-200.0, -128.0), 0.0);
    assert_eq!(db_to_level(0.0, -128.0), 1.0);
    assert_eq!(db_to_level(6.0, -128.0), 1.0);
    for step in 0..=100 {
        let level = step as f32 / 100.0;
        let back = db_to_level(level_to_db(level, -96.0), -96.0);
        assert!((back - level).abs() < 1e-5, "{level} -> {back}");
    }
}

#[test]
fn decibel_scale_tapers_and_caps_at_0_db() {
    let scale = Scale::Decibel {
        min: DEFAULT_MIN_RAW,
        max: 0,
    };
    assert_eq!(encode(scale, 0.0), Some(-24576));
    assert_eq!(encode(scale, 1.0), Some(0));
    // 0.5 -> -28.118 dB -> -7198 (1/256 dB).
    assert_eq!(encode(scale, 0.5), Some(-7198));
    assert!((decode(scale, -7198) - 0.5).abs() < 0.001);
    assert_eq!(decode(scale, -24576), 0.0);
    assert_eq!(decode(scale, i16::MIN), 0.0);
    // Device allows +6 dB (Scarlett 1st Gen): unity still writes 0 dB.
    let scarlett = Scale::Decibel {
        min: i16::MIN,
        max: 6 * 256,
    };
    assert_eq!(encode(scarlett, 1.0), Some(0));
    assert_eq!(encode(scarlett, 0.0), Some(i16::MIN));
    assert_eq!(decode(scarlett, 6 * 256), 1.0);
    // Device max below 0 dB caps unity there.
    let capped = Scale::Decibel {
        min: -10240,
        max: -256,
    };
    assert_eq!(encode(capped, 1.0), Some(-256));
    assert_eq!(encode(capped, f32::NAN), None);
}

#[test]
fn selection_table_matches_each_family() {
    let id14 = id14_descriptor();
    let mut scarlett2_blob = id14.clone();
    scarlett2_blob.extend([9, 0x04, 5, 0, 0, 0xFF, 0, 0, 0]);
    let cases: &[(u16, u16, &[u8], &str)] = &[
        (0x2708, 0x0008, &id14, "Uac(36/12 [0] VendorLinear)"),
        (0x2708, 0x0002, &id14, "Uac(36/12 [0] VendorLinear)"),
        (0x2708, 0x000d, &id14, "Uac(36/12 [0] VendorLinear)"),
        (0x1235, 0x8012, &id14, "Uac(0a/02 [0] Decibel)"),
        (0x1235, 0x800c, &id14, "Uac(0a/02 [0] Decibel)"),
        (
            0x1235,
            0x8215,
            &scarlett2_blob,
            "Scarlett2(5 Scarlett 18i20 Gen3)",
        ),
        (
            0x1235,
            0x821a,
            &scarlett2_blob,
            "Scarlett2(5 Scarlett 4i4 Gen4)",
        ),
        (0x194f, 0x010c, &id14, "PreSonus"),
        (0x194f, 0x010d, &id14, "PreSonus"),
        (0x194f, 0x0107, &id14, "PreSonus"),
        (0x0644, 0x8047, &id14, "Tascam"),
        (0x2a39, 0x3fb0, &id14, "Rme"),
    ];
    for (vid, pid, blob, want) in cases {
        let mut transport = write_only();
        let got = match resolve(*vid, *pid, blob, &mut transport) {
            Some(UsbVolumeControl::Uac(node)) => format!(
                "Uac({:02x}/{:02x} {:?} {})",
                node.entity,
                node.selector,
                node.channels,
                if node.scale == Scale::VendorLinear {
                    "VendorLinear"
                } else {
                    "Decibel"
                }
            ),
            Some(UsbVolumeControl::Scarlett2(device)) => {
                format!("Scarlett2({} {})", device.interface, device.model.name)
            }
            Some(other) => format!("{other:?}"),
            None => "None".to_string(),
        };
        assert_eq!(&got, want, "{vid:04x}:{pid:04x}");
        assert!(
            transport.writes().is_empty(),
            "resolve wrote to {vid:04x}:{pid:04x}"
        );
    }
    // Scarlett2 without a vendor interface, Gen4 FCP and Solo/2i2: no Scarlett2 control.
    for pid in [0x8215_u16, 0x821b, 0x8211, 0x8210] {
        let control = resolve(0x1235, pid, &uac1_descriptor(), &mut write_only());
        assert!(
            !matches!(control, Some(UsbVolumeControl::Scarlett2(_))),
            "{pid:04x}"
        );
    }
}

#[test]
fn audient_unconfirmed_models_need_a_get_cur_answer() {
    let blob = id14_descriptor();
    // iD4 (unconfirmed): node answers -> vendor node.
    let mut answers = uac(Some(-100), None);
    let control = resolve(0x2708, 0x0003, &blob, &mut answers);
    assert_eq!(uac_control(&control).entity, 0x36);
    assert_eq!(answers.requests[0].w_index, 0x3600);
    // Node silent -> falls through to the generic per-channel FU 12.
    let mut silent = MockTransport::new(Uac::default(), |state, request, data| {
        if request.w_index == 0x3600 {
            return Err(stall());
        }
        state.cur = Some(-512);
        uac_handler(state, request, data)
    });
    let control = resolve(0x2708, 0x0003, &blob, &mut silent);
    assert_eq!(uac_control(&control).entity, 12);
    // Confirmed models resolve without any transfer.
    let mut none = write_only();
    assert!(resolve(0x2708, 0x0008, &blob, &mut none).is_some());
    assert!(none.requests.is_empty());
    // Descriptor without entity 0x36 never gets the vendor node.
    let control = resolve(
        0x2708,
        0x0008,
        &uac1_descriptor(),
        &mut uac(Some(0), Some((-10240, 0))),
    );
    assert_eq!(uac_control(&control).entity, 7);
}

/// UAC2 AC interface with FU 0x0a (channels 1 and 2 volume, no master)
/// between USB-Streaming input 1 and Speaker 3, like the EVO 4.
fn evo_descriptor() -> Vec<u8> {
    let mut blob: Vec<u8> = vec![9, 0x02, 0x00, 0x00, 2, 1, 0, 0x80, 0x32];
    blob.extend([9, 0x04, 0, 0, 0, 0x01, 0x01, 0x20, 0]);
    blob.extend([9, 0x24, 0x01, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00]);
    blob.extend([
        17, 0x24, 0x02, 1, 0x01, 0x01, 0, 9, 2, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    blob.extend([
        18, 0x24, 0x06, 0x0a, 1, 0, 0, 0, 0, 0x0C, 0, 0, 0, 0x0C, 0, 0, 0, 0,
    ]);
    blob.extend([12, 0x24, 0x03, 3, 0x01, 0x03, 0, 0x0a, 9, 0, 0, 0]);
    blob
}

#[test]
fn evo_4_uses_fu_0a_channels_1_and_2_over_minus_96_db() {
    let topology = parse_topology(&evo_descriptor());
    let fu = topology.unit(0x0a).unwrap();
    assert_eq!(fu.channel_volumes, vec![1, 2]);
    assert!(!fu.master_volume);
    let control = resolve(0x2708, 0x0006, &evo_descriptor(), &mut write_only());
    let node = uac_control(&control);
    assert_eq!((node.entity, node.interface, node.uac2), (0x0a, 0, true));
    assert_eq!(node.channels, vec![1, 2]);
    assert_eq!(node.request(1, true).w_index, 0x0A00);
    assert_eq!(node.request(2, true).w_value, 0x0202);
    assert_eq!(
        node.scale,
        Scale::Decibel {
            min: -96 * 256,
            max: 0
        }
    );
    // EVO 8 (unconfirmed): enabled only when GET_CUR on ch 1 answers.
    let mut answers = uac(Some(-2560), None);
    assert!(matches!(
        resolve(0x2708, 0x0007, &evo_descriptor(), &mut answers),
        Some(UsbVolumeControl::Uac(_))
    ));
    let mut silent = uac(None, None);
    assert!(resolve(0x2708, 0x0007, &evo_descriptor(), &mut silent).is_none());
}

#[test]
fn generic_master_fu_uses_uac1_min_max() {
    let mut transport = uac(Some(-2560), Some((-10240, 512)));
    let control = resolve(0x1234, 0x5678, &uac1_descriptor(), &mut transport);
    let node = uac_control(&control);
    assert_eq!((node.entity, node.channels.as_slice()), (7, &[0_u8][..]));
    assert!(!node.uac2);
    assert_eq!(
        node.scale,
        Scale::Decibel {
            min: -10240,
            max: 512
        }
    );
    let codes: Vec<u8> = transport.requests.iter().map(|r| r.b_request).collect();
    assert_eq!(codes, vec![0x82, 0x83]);
    assert!(transport.requests.iter().all(|r| r.w_index == 0x0700));
}

#[test]
fn generic_per_channel_fu_reads_range_on_channel_1() {
    let mut transport = uac(Some(-512), Some((-12800, 0)));
    let control = resolve(0x1234, 0x5678, &id14_descriptor(), &mut transport);
    let node = uac_control(&control);
    assert_eq!((node.entity, node.channels.clone()), (12, vec![1, 2]));
    assert_eq!(transport.requests[0].w_value, 0x0201);
    assert_eq!(transport.requests[0].b_request, 0x02);
    assert_eq!(
        node.scale,
        Scale::Decibel {
            min: -12800,
            max: 0
        }
    );
}

#[test]
fn generic_fu_without_range_needs_get_cur_and_defaults_to_minus_96() {
    let mut transport = uac(Some(-512), None);
    let control = resolve(0x1234, 0x5678, &id14_descriptor(), &mut transport);
    assert_eq!(
        uac_control(&control).scale,
        Scale::Decibel {
            min: DEFAULT_MIN_RAW,
            max: 0
        }
    );
    assert!(resolve(0x1234, 0x5678, &id14_descriptor(), &mut uac(None, None)).is_none());
    assert!(resolve(0x1234, 0x5678, &uac1_descriptor(), &mut uac(None, None)).is_none());
}

fn per_channel_session() -> ControlSession {
    ControlSession::new(UsbVolumeControl::Uac(UacNode {
        entity: 0x0a,
        selector: FU_VOLUME_SELECTOR,
        channels: vec![1, 2],
        interface: 0,
        uac2: true,
        scale: Scale::Decibel {
            min: DEFAULT_MIN_RAW,
            max: 0,
        },
    }))
}

#[test]
fn readable_write_reads_first_writes_each_channel_then_reads_back() {
    let mut session = per_channel_session();
    let mut transport = uac(Some(-24576), None);
    let held = session.set_level(&mut transport, 0.5).unwrap();
    assert!((held - 0.5).abs() < 0.001);
    let kinds: Vec<(u8, u16)> = transport
        .requests
        .iter()
        .map(|r| (r.bm_request_type, r.w_value))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (0xA1, 0x0201),
            (0x21, 0x0201),
            (0x21, 0x0202),
            (0xA1, 0x0201)
        ]
    );
    assert_eq!(transport.payloads[1], (-7198_i16).to_le_bytes());
    assert_eq!(transport.payloads[2], (-7198_i16).to_le_bytes());
    // Out-of-range levels clamp; NaN is refused before any transfer.
    session.set_level(&mut transport, 3.0).unwrap();
    assert_eq!(transport.state.cur, Some(0));
    let count = transport.requests.len();
    assert!(session.set_level(&mut transport, f32::NAN).is_err());
    assert_eq!(transport.requests.len(), count);
}

#[test]
fn readable_write_refuses_when_the_first_read_fails() {
    let mut session = per_channel_session();
    let mut transport = uac(None, None);
    assert!(session.set_level(&mut transport, 0.5).is_err());
    assert!(transport.writes().is_empty());
}

#[test]
fn readable_write_reports_a_value_that_did_not_stick() {
    let mut session = per_channel_session();
    let mut transport = uac(Some(-24576), None);
    transport.state.ignore_set = true;
    let error = session.set_level(&mut transport, 0.8).unwrap_err();
    assert!(error.to_string().contains("kept"), "{error}");
}

#[test]
fn write_only_devices_start_silent_and_report_the_last_write() {
    for control in [
        UsbVolumeControl::PreSonus,
        UsbVolumeControl::Tascam,
        UsbVolumeControl::Rme,
    ] {
        let mut session = ControlSession::new(control);
        let mut transport = write_only();
        assert!(!session.control.readback());
        assert!(session.writable());
        // Before any write: 0.0, never unity, and no transfer.
        assert_eq!(session.level(&mut transport).unwrap(), 0.0);
        assert!(!session.knows_level(), "a guess, not the level it has");
        assert!(transport.requests.is_empty());
        // A first "volume up" step from the safe start is quiet.
        let held = session.set_level(&mut transport, 0.05).unwrap();
        assert!(level_to_db(held, -96.0) < -70.0);
        assert!(session.knows_level());
        assert_eq!(session.level(&mut transport).unwrap(), held);
        let held = session.set_level(&mut transport, 0.7).unwrap();
        assert_eq!(session.level(&mut transport).unwrap(), held);
        // No GET is ever sent to a write-only device.
        assert!(transport.requests.iter().all(|r| r.bm_request_type == 0x40));
    }
}

#[test]
fn write_only_transfers_are_byte_exact() {
    let mut presonus = write_only();
    UsbVolumeControl::PreSonus
        .write(&mut presonus, 1.0)
        .unwrap();
    assert_eq!(presonus.requests.len(), 2);
    assert_eq!(presonus.payloads[0][20..28], [0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(presonus.payloads[1][20..28], [1, 0, 0, 0, 0, 0, 0, 1]);
    UsbVolumeControl::PreSonus
        .write(&mut presonus, 0.0)
        .unwrap();
    assert_eq!(presonus.payloads[2][24..28], [0, 0, 0, 0]);

    let mut tascam = write_only();
    let held = UsbVolumeControl::Tascam.write(&mut tascam, 0.0).unwrap();
    assert_eq!(held, 0.0);
    assert_eq!(tascam.payloads[0][8], 0x81);
    assert_eq!(tascam.requests[0].b_request, 0x1D);

    let mut rme = write_only();
    UsbVolumeControl::Rme.write(&mut rme, 1.0).unwrap();
    let pairs: Vec<(u16, u16, u16)> = rme
        .requests
        .iter()
        .map(|r| (r.w_value, r.w_index, r.w_length))
        .collect();
    assert_eq!(pairs, vec![(0x2000, 992, 0), (0x2000, 993, 0)]);
    assert!(rme.payloads.iter().all(Vec::is_empty));
}

#[test]
fn write_only_failure_keeps_the_previous_level() {
    let mut session = ControlSession::new(UsbVolumeControl::Rme);
    let mut ok = write_only();
    let held = session.set_level(&mut ok, 0.3).unwrap();
    let mut failing = MockTransport::new((), |_, _, _| Err(stall()));
    assert!(session.set_level(&mut failing, 0.9).is_err());
    assert_eq!(session.level(&mut failing).unwrap(), held);
}

#[test]
fn tascam_writes_are_paced_20_ms_apart() {
    let mut session = ControlSession::new(UsbVolumeControl::Tascam);
    let mut transport = write_only();
    session.set_level(&mut transport, 0.2).unwrap();
    assert!(transport.sleeps.is_empty());
    session.set_level(&mut transport, 0.3).unwrap();
    assert_eq!(transport.sleeps.len(), 1);
    assert!(transport.sleeps[0] <= Duration::from_millis(20));
    assert!(transport.sleeps[0] > Duration::ZERO);
    let now = Instant::now();
    assert_eq!(pace(None, now, Duration::from_millis(20)), Duration::ZERO);
    assert_eq!(
        pace(
            Some(now),
            now + Duration::from_millis(5),
            Duration::from_millis(20)
        ),
        Duration::from_millis(15)
    );
    assert_eq!(
        pace(
            Some(now),
            now + Duration::from_millis(50),
            Duration::from_millis(20)
        ),
        Duration::ZERO
    );
    // Other controls are not paced.
    assert_eq!(UsbVolumeControl::Rme.write_interval(), Duration::ZERO);
}

#[test]
fn read_only_scarlett_gen4_refuses_writes_without_transfers() {
    let model = scarlett2::find_model(0x821a).unwrap();
    let mut session = ControlSession::new(UsbVolumeControl::Scarlett2(scarlett2::Device::new(
        0, model,
    )));
    assert!(!session.writable());
    let mut transport = write_only();
    let error = session.set_level(&mut transport, 0.5).unwrap_err();
    assert!(error.is_unsupported());
    assert!(transport.requests.is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn descriptor_parsers_never_panic_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        let topology = parse_topology(&bytes);
        let _ = topology.playback_path();
        let _ = parse_range(&bytes);
    }

    #[test]
    fn descriptor_parsers_never_panic_on_mutated_descriptors(bytes in mutated_descriptor(id14_descriptor())) {
        let topology = parse_topology(&bytes);
        let _ = topology.playback_path();
        let _ = parse_range(&bytes);
    }

    #[test]
    fn descriptor_parsers_never_panic_on_mutated_uac1_descriptors(bytes in mutated_descriptor(uac1_descriptor())) {
        let topology = parse_topology(&bytes);
        let _ = topology.playback_path();
        let _ = parse_range(&bytes);
    }
}
