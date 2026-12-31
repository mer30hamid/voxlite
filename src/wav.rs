//! WAV decoding: any PCM/float WAV, any channel count, any sample rate,
//! converted to 16 kHz mono f32 for tinyasr. Non-WAV input is rejected
//! with a clear message (no mp3/m4a conversion by design).

use std::io::Cursor;

pub const TARGET_RATE: u32 = 16_000;

pub fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(
            "only WAV audio is supported; convert the file to WAV (16 kHz mono PCM) and retry"
                .to_string(),
        );
    }
    let mut reader = hound::WavReader::new(Cursor::new(bytes))
        .map_err(|e| format!("invalid WAV file: {e}"))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;

    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("invalid WAV samples: {e}"))?,
        hound::SampleFormat::Int => {
            let bits = spec.bits_per_sample;
            let scale = 1.0 / (1i64 << (bits.saturating_sub(1).min(31))) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("invalid WAV samples: {e}"))?
        }
    };

    // Downmix to mono.
    let mono: Vec<f32> = if channels == 1 {
        interleaved
    } else {
        interleaved
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect()
    };

    Ok(resample(&mono, spec.sample_rate, TARGET_RATE))
}

/// Linear-interpolation resample. Dictation clients normally send 16 kHz
/// already; this only has to be good enough for other rates.
fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input[idx];
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = hound::WavWriter::new(&mut buf, spec).unwrap();
            for s in samples {
                w.write_sample(*s).unwrap();
            }
            w.finalize().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn mono_16k_passthrough() {
        let wav = make_wav(16_000, 1, &[0, 16384, -16384]);
        let out = decode_wav(&wav).unwrap();
        assert_eq!(out.len(), 3);
        assert!((out[1] - 0.5).abs() < 0.001);
    }

    #[test]
    fn stereo_48k_downmix_resample() {
        let samples: Vec<i16> = (0..4800).flat_map(|_| [16384i16, 16384]).collect();
        let wav = make_wav(48_000, 2, &samples);
        let out = decode_wav(&wav).unwrap();
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|v| (v - 0.5).abs() < 0.001));
    }

    #[test]
    fn rejects_non_wav() {
        assert!(decode_wav(b"ID3\x03\x00not a wav file at all").is_err());
    }
}
