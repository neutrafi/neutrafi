//! Write-only vendor requests (PreSonus Studio 18xx, TASCAM US-16x08, RME
//! Babyface Pro FS in class-compliant mode). Pure encoders; the session in
//! the parent module sends them. None of these devices answer a GET for the
//! level, so the parent caches the last written level.

use super::{level_to_db, ControlRequest};

/// Vendor-specific OUT request to the device recipient.
pub const REQUEST_TYPE_VENDOR_OUT: u8 = 0x40;

/// Lower end of the taper for linear-gain devices. Level 0 is sent as an
/// explicit mute (raw 0), so this only shapes the curve above silence.
pub const LINEAR_MIN_DB: f64 = -96.0;

// PreSonus Studio 1810c / 1824c / 1824 (kernel mixer_s1810c.c).
pub const PRESONUS_REQUEST: u8 = 0xA0;
const PRESONUS_SELECTOR: u32 = 0x65;
const PRESONUS_TAG: u32 = 0x5061_7269; // "irPa" on the wire
const PRESONUS_LENGTH: u32 = 0x14;
/// Unity gain (0 dB) on the PreSonus linear scale.
pub const PRESONUS_UNITY: u32 = 1 << 24;

/// Linear gain for PreSonus: `round(2^24 * 10^(dB/20))`, capped at 0 dB.
pub fn presonus_gain(db: f64) -> u32 {
    let gain = (f64::from(PRESONUS_UNITY) * 10f64.powf(db.min(0.0) / 20.0)).round();
    (gain as u32).min(PRESONUS_UNITY)
}

/// Raw PreSonus gain for a level: 0 is mute, 1 is 0 dB.
pub fn presonus_raw(level: f32) -> u32 {
    if level <= 0.0 {
        0
    } else {
        presonus_gain(level_to_db(level, LINEAR_MIN_DB))
    }
}

/// 28-byte main-pair packet: seven little-endian u32
/// `{sel 0x65, b 0 (main), tag, len 0x14, c 0, d (0 = L, 1 = R), e gain}`.
pub fn presonus_packet(side: u32, gain: u32) -> [u8; 28] {
    let words = [
        PRESONUS_SELECTOR,
        0,
        PRESONUS_TAG,
        PRESONUS_LENGTH,
        0,
        side,
        gain,
    ];
    let mut packet = [0_u8; 28];
    for (index, word) in words.iter().enumerate() {
        packet[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    packet
}

pub fn presonus_request() -> ControlRequest {
    ControlRequest {
        bm_request_type: REQUEST_TYPE_VENDOR_OUT,
        b_request: PRESONUS_REQUEST,
        w_value: 0,
        w_index: 0,
        w_length: 28,
    }
}

// TASCAM US-16x08 (kernel mixer_us16x08.c).
pub const TASCAM_REQUEST: u8 = 0x1D;
pub const TASCAM_MIN_DB: f64 = -127.0;

/// Master level in integer dB, -127..0 (the device allows +6; capped at 0).
pub fn tascam_db(level: f32) -> i8 {
    let db = level_to_db(level, TASCAM_MIN_DB).round();
    db.clamp(TASCAM_MIN_DB, 0.0) as i8
}

/// 11-byte master message `61 02 02 62 02 01 81 02 VV 00 00`.
pub fn tascam_packet(db: i8) -> [u8; 11] {
    [
        0x61,
        0x02,
        0x02,
        0x62,
        0x02,
        0x01,
        0x81,
        0x02,
        db.to_le_bytes()[0],
        0x00,
        0x00,
    ]
}

pub fn tascam_request() -> ControlRequest {
    ControlRequest {
        bm_request_type: REQUEST_TYPE_VENDOR_OUT,
        b_request: TASCAM_REQUEST,
        w_value: 0,
        w_index: 0,
        w_length: 11,
    }
}

// RME Babyface Pro FS, class-compliant mode (kernel mixer_quirks.c).
pub const RME_REQUEST: u8 = 0x12;
/// 0 dB on the 18-bit linear gain scale.
pub const RME_UNITY: u32 = 32768;
/// Mixer indices of the main pair (AN1, AN2).
pub const RME_MAIN_PAIR: [u16; 2] = [992, 993];

/// 18-bit linear gain: 0 = -inf, 32768 = 0 dB (capped there).
pub fn rme_gain(db: f64) -> u32 {
    let gain = (f64::from(RME_UNITY) * 10f64.powf(db.min(0.0) / 20.0)).round();
    (gain as u32).min(RME_UNITY)
}

pub fn rme_raw(level: f32) -> u32 {
    if level <= 0.0 {
        0
    } else {
        rme_gain(level_to_db(level, LINEAR_MIN_DB))
    }
}

/// No data stage: wValue = (v >> 2) & 0xFFFF, wIndex = idx | ((v & 3) << 14).
pub fn rme_request(index: u16, gain: u32) -> ControlRequest {
    ControlRequest {
        bm_request_type: REQUEST_TYPE_VENDOR_OUT,
        b_request: RME_REQUEST,
        w_value: ((gain >> 2) & 0xFFFF) as u16,
        w_index: index | (((gain & 3) as u16) << 14),
        w_length: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presonus_minus_10_db_packet_is_byte_exact() {
        let gain = presonus_gain(-10.0);
        assert_eq!(gain, 0x0050_F44E);
        assert_eq!(
            presonus_packet(0, gain),
            [
                0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x69, 0x72, 0x61, 0x50, 0x14, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4E, 0xF4, 0x50, 0x00,
            ]
        );
        // Right channel differs only in `d`.
        let right = presonus_packet(1, gain);
        assert_eq!(&right[20..24], &[1, 0, 0, 0]);
        let request = presonus_request();
        assert_eq!(
            (
                request.bm_request_type,
                request.b_request,
                request.w_value,
                request.w_index
            ),
            (0x40, 0xA0, 0, 0)
        );
    }

    #[test]
    fn presonus_caps_at_unity_and_mutes_at_zero() {
        assert_eq!(presonus_gain(0.0), PRESONUS_UNITY);
        assert_eq!(presonus_gain(6.0), PRESONUS_UNITY);
        assert_eq!(presonus_raw(1.0), PRESONUS_UNITY);
        assert_eq!(presonus_raw(5.0), PRESONUS_UNITY);
        assert_eq!(presonus_raw(0.0), 0);
        assert!(presonus_raw(0.01) > 0 && presonus_raw(0.01) < presonus_raw(0.5));
    }

    #[test]
    fn tascam_packet_carries_signed_db_byte() {
        assert_eq!(
            tascam_packet(-20),
            [0x61, 0x02, 0x02, 0x62, 0x02, 0x01, 0x81, 0x02, 0xEC, 0x00, 0x00]
        );
        assert_eq!(tascam_packet(0)[8], 0x00);
        assert_eq!(tascam_packet(-127)[8], 0x81);
        assert_eq!(tascam_db(0.0), -127);
        assert_eq!(tascam_db(1.0), 0);
        assert_eq!(tascam_db(3.0), 0);
        let request = tascam_request();
        assert_eq!(
            (request.bm_request_type, request.b_request, request.w_length),
            (0x40, 0x1D, 11)
        );
    }

    #[test]
    fn rme_encodes_unity_and_minus_20_db() {
        assert_eq!(rme_gain(0.0), 32768);
        let unity = rme_request(992, rme_gain(0.0));
        assert_eq!(
            (
                unity.bm_request_type,
                unity.b_request,
                unity.w_value,
                unity.w_index,
                unity.w_length
            ),
            (0x40, 0x12, 0x2000, 0x03E0, 0)
        );
        // -20 dB: v = round(3276.8) = 3277 = 0b1100_1100_1101.
        assert_eq!(rme_gain(-20.0), 3277);
        let quiet = rme_request(993, rme_gain(-20.0));
        assert_eq!((quiet.w_value, quiet.w_index), (0x0333, 0x43E1));
        assert_eq!(rme_gain(12.0), 32768);
        assert_eq!(rme_raw(0.0), 0);
        assert_eq!(rme_request(992, 0).w_value, 0);
    }
}
