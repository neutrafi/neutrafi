//! Export of impulse-response samples as 32-bit float WAV. The caller supplies
//! the writer, so this module never opens a file.

use std::io::{Seek, Write};

/// Why an impulse-response WAV could not be written.
#[derive(Debug, thiserror::Error)]
pub enum WavExportError {
    #[error("{0}")]
    Header(hound::Error),
    #[error("{0}")]
    Sample(hound::Error),
    #[error("{0}")]
    Finish(hound::Error),
}

/// Write `channels` (one sample vector per channel, all the same length) as
/// interleaved 32-bit float WAV at `sample_rate`.
pub fn write_impulse_wav<W: Write + Seek>(
    writer: W,
    channels: &[Vec<f64>],
    sample_rate: u32,
) -> Result<(), WavExportError> {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::new(writer, spec).map_err(WavExportError::Header)?;
    let frames = channels.first().map(Vec::len).unwrap_or(0);
    for frame in 0..frames {
        for channel in channels {
            writer
                .write_sample(channel[frame] as f32)
                .map_err(WavExportError::Sample)?;
        }
    }
    writer.finalize().map_err(WavExportError::Finish)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stereo_impulse_writes_interleaved_float_wav() {
        let channels = vec![vec![1.0, 0.5, 0.25], vec![0.0, -0.5, -0.25]];
        let mut bytes = Cursor::new(Vec::new());
        write_impulse_wav(&mut bytes, &channels, 48_000).expect("write");
        let mut reader = hound::WavReader::new(Cursor::new(bytes.into_inner())).expect("read");
        let spec = reader.spec();
        assert_eq!(spec.channels, 2);
        assert_eq!(spec.sample_rate, 48_000);
        assert_eq!(spec.bits_per_sample, 32);
        assert_eq!(spec.sample_format, hound::SampleFormat::Float);
        let samples: Vec<f32> = reader
            .samples::<f32>()
            .map(|s| s.expect("sample"))
            .collect();
        assert_eq!(samples, vec![1.0, 0.0, 0.5, -0.5, 0.25, -0.25]);
    }
}
