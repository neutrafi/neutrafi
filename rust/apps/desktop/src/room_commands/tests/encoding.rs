use super::*;
use crate::room_commands::cache::{AnalysisCache, CachedAnalysis};

fn decode_error(input: &str) -> (String, String) {
    let error = decode_base64(input).expect_err("input refused");
    let value = serde_json::to_value(&error).unwrap();
    (
        value["code"].as_str().unwrap().to_string(),
        value["message"].as_str().unwrap().to_string(),
    )
}

#[test]
fn base64_decodes_padding_urlsafe_and_whitespace() {
    let cases: [(&str, &[u8]); 7] = [
        ("", b""),
        ("TWE=", b"Ma"),
        ("TQ==", b"M"),
        ("TQ", b"M"),
        ("T W\r\nFu", b"Man"),
        ("+/8=", &[0xfb, 0xff]),
        ("-_8=", &[0xfb, 0xff]),
    ];
    for (input, expected) in cases {
        assert_eq!(decode_base64(input).unwrap(), expected, "input {input:?}");
    }
}

#[test]
fn base64_refuses_bad_characters_padding_in_the_middle_and_truncation() {
    let cases = [
        ("TWF!", "invalid base64 character '!'"),
        ("TQ==TQ==", "base64 data follows padding"),
        ("T", "truncated base64 payload"),
        ("TWFuT", "truncated base64 payload"),
    ];
    for (input, message) in cases {
        let (code, text) = decode_error(input);
        assert_eq!(code, "room.import.base64", "input {input:?}");
        assert_eq!(text, message, "input {input:?}");
    }
}

#[test]
fn band_kind_and_channel_default_and_map_to_filters() {
    let band: RoomDesignBand =
        serde_json::from_str(r#"{"hz": 100.0, "gainDb": -3.0, "q": 1.0}"#).unwrap();
    assert_eq!(band.kind, "peaking");
    assert_eq!(band.channel, "both");
    assert_eq!(band.filter_kind(), nf_eq::FilterKind::Peaking);
    assert_eq!(band.eq_channel(), nf_eq::Channel::Both);

    let cases = [
        ("lowShelf", nf_eq::FilterKind::LowShelf),
        ("highShelf", nf_eq::FilterKind::HighShelf),
        ("lowPass", nf_eq::FilterKind::LowPass),
        ("highPass", nf_eq::FilterKind::HighPass),
        ("notch", nf_eq::FilterKind::Notch),
        ("bandPass", nf_eq::FilterKind::BandPass),
        ("allPass", nf_eq::FilterKind::AllPass),
        ("unknown", nf_eq::FilterKind::Peaking),
    ];
    for (kind, expected) in cases {
        let band = RoomDesignBand {
            kind: kind.to_string(),
            ..band.clone()
        };
        assert_eq!(band.filter_kind(), expected, "kind {kind}");
    }
    let channels = [
        ("left", nf_eq::Channel::Left),
        ("right", nf_eq::Channel::Right),
        ("both", nf_eq::Channel::Both),
        ("centre", nf_eq::Channel::Both),
    ];
    for (name, expected) in channels {
        let band = RoomDesignBand {
            channel: name.to_string(),
            ..band.clone()
        };
        assert_eq!(band.eq_channel(), expected, "channel {name}");
    }
}

fn cached(id: &str) -> CachedAnalysis {
    CachedAnalysis {
        sample_rate: 48_000,
        samples: vec![1.0],
        right_samples: None,
        summary: serde_json::from_value(serde_json::json!({
            "analysisId": id,
            "kind": "room",
            "source": "test",
            "sampleRate": 48000,
            "directDelaySamples": null,
            "directDelayMs": null,
            "direct": null,
            "snrDb": null,
            "rt60": null,
            "rt60Bands": [],
            "magnitude": [],
            "modes": [],
            "irAvailable": false,
            "notes": []
        }))
        .unwrap(),
    }
}

#[test]
fn analysis_cache_evicts_oldest_and_reinsert_refreshes_order() {
    let mut cache = AnalysisCache::default();
    for index in 0..MAX_CACHED_ANALYSES {
        cache.insert(cached(&format!("a{index}")));
    }
    assert!(cache.get("a0").is_some());
    // Re-inserting a0 makes it the newest, so a1 is evicted next.
    cache.insert(cached("a0"));
    cache.insert(cached("extra"));
    assert!(cache.get("a0").is_some(), "refreshed entry kept");
    assert!(cache.get("a1").is_none(), "oldest entry evicted");
    assert_eq!(cache.get("extra").unwrap().sample_rate, 48_000);
    assert!(cache.get("missing").is_none());
    let ids: Vec<String> = (0..MAX_CACHED_ANALYSES)
        .map(|index| format!("a{index}"))
        .chain(["extra".to_string()])
        .collect();
    let kept = ids.iter().filter(|id| cache.get(id).is_some()).count();
    assert_eq!(kept, MAX_CACHED_ANALYSES);
}
