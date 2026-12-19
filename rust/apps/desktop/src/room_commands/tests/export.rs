use super::*;
use std::io::{Seek, SeekFrom, Write};

/// Byte sink that accepts `limit` bytes, then fails every write and seek.
struct LimitedSink {
    bytes: Vec<u8>,
    limit: usize,
    position: usize,
}

impl Write for LimitedSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.position + buf.len() > self.limit {
            return Err(std::io::Error::other("sink full"));
        }
        self.bytes.extend_from_slice(buf);
        self.position += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for LimitedSink {
    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::other("seek refused"))
    }
}

fn write_error_message(error: &RoomCommandError) -> (String, String) {
    let value = serde_json::to_value(error).expect("serialize");
    (
        value["code"].as_str().expect("code").to_string(),
        value["message"].as_str().expect("message").to_string(),
    )
}

/// Find the first `data` chunk and return its little-endian f32 samples.
fn data_samples(wav: &[u8]) -> Vec<f32> {
    let start = wav
        .windows(4)
        .position(|window| window == b"data")
        .expect("data chunk");
    let size = u32::from_le_bytes(wav[start + 4..start + 8].try_into().unwrap()) as usize;
    wav[start + 8..start + 8 + size]
        .chunks(4)
        .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
        .collect()
}

#[test]
fn profile_export_errors_map_to_their_documented_codes() {
    let cases = [
        (
            ExportError::NotRoom {
                id: "flat-1".to_string(),
            },
            "room.redesign.not_room",
            "profile `flat-1` has no room correction",
        ),
        (
            ExportError::SampleRate { sample_rate: 7_999 },
            "room.export.sample_rate",
            "sample rate 7999 Hz is outside 8000 to 384000 Hz",
        ),
    ];
    for (error, code, message) in cases {
        let (got_code, got_message) = write_error_message(&profile_export_error(error));
        assert_eq!((got_code.as_str(), got_message.as_str()), (code, message));
    }
}

#[test]
fn wav_export_errors_keep_the_failing_step_in_the_message() {
    let mut sink = LimitedSink {
        bytes: Vec::new(),
        limit: 0,
        position: 0,
    };
    let header = nf_room::export::write_impulse_wav(&mut sink, &[vec![0.0]], 48_000)
        .expect_err("header write fails");
    let (code, message) = write_error_message(&wav_export_error(header));
    assert_eq!(code, "io");
    assert_eq!(message, "create WAV: sink full");
}

#[test]
fn stereo_impulse_writes_interleaved_float_wav_to_the_path() {
    let temp = TempDir::new();
    let path = temp.path.join("impulse.wav");
    let channels = vec![vec![1.0, 0.5, 0.25], vec![0.0, -0.5, -0.25]];
    write_impulse_wav(&path, &channels, 96_000).expect("write");

    let bytes = fs::read(&path).expect("read back");
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    // hound writes WAVE_FORMAT_EXTENSIBLE (0xFFFE) for 32-bit float.
    let format = u16::from_le_bytes([bytes[20], bytes[21]]);
    assert!(format == 3 || format == 0xFFFE, "format tag {format:#x}");
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2, "channels");
    assert_eq!(
        u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
        96_000
    );
    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 32);
    assert_eq!(data_samples(&bytes), vec![1.0, 0.0, 0.5, -0.5, 0.25, -0.25]);
}

#[test]
fn impulse_wav_into_a_missing_folder_reports_create_failure() {
    let temp = TempDir::new();
    let path = temp.path.join("no-such-folder").join("impulse.wav");
    let error = write_impulse_wav(&path, &[vec![0.0]], 48_000).expect_err("refused");
    let (code, message) = write_error_message(&error);
    assert_eq!(code, "io");
    assert!(message.starts_with("create WAV: "), "message was {message}");
    assert!(!path.exists());
}
