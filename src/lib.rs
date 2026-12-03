//! Safe Rust bindings for the SILK v3 speech codec.
//!
//! # Quick Start
//! ```
//! use silk_codec::{SilkFormat, SilkEncoder, SilkDecoder, inspect_silk};
//!
//! let pcm = vec![0i16; 24_000 / 50 * 5]; // 100 ms of silence at 24 kHz
//! let mut encoder = SilkEncoder::builder().sample_rate(24_000).bit_rate(24_000).build()?;
//! let silk = encoder.encode(&pcm, SilkFormat::Tencent)?;
//!
//! let info = inspect_silk(&silk)?;
//! assert_eq!(info.frame_count, 5);
//!
//! let mut decoder = SilkDecoder::builder().output_sample_rate(24_000).build()?;
//! let decoded = decoder.decode(&silk)?;
//! assert_eq!(decoded.len(), pcm.len());
//! # Ok::<(), silk_codec::SilkError>(())
//! ```

mod config;
mod decoder;
mod encoder;
mod error;
mod ffi;
mod inspect;

pub use config::{
    FRAME_DURATION_MS, MAX_INTERNAL_FRAMES, MAX_PAYLOAD_BYTES, SILK_HEADER, SUPPORTED_SAMPLE_RATES,
    SilkFormat, TENCENT_PREFIX, TailPolicy,
};
pub use decoder::{DecoderBuilder, SilkDecoder};
pub use encoder::{EncoderBuilder, SilkEncoder};
pub use error::SilkError;
pub use ffi::sdk_version;
pub use inspect::{SilkInfo, inspect_silk, is_silk};

/// Decodes a SILK v3 byte stream into little-endian signed 16-bit mono PCM bytes (`s16le`).
pub fn decode_silk<R: AsRef<[u8]>>(src: R, sample_rate: i32) -> Result<Vec<u8>, SilkError> {
    let mut decoder = SilkDecoder::builder()
        .output_sample_rate(sample_rate)
        .build()?;
    decoder.decode_bytes(src.as_ref())
}

/// Encodes little-endian signed 16-bit mono PCM bytes (`s16le`) into a SILK v3 stream.
pub fn encode_silk<R: AsRef<[u8]>>(
    src: R,
    sample_rate: i32,
    bit_rate: i32,
    tencent: bool,
) -> Result<Vec<u8>, SilkError> {
    let mut encoder = SilkEncoder::builder()
        .sample_rate(sample_rate)
        .bit_rate(bit_rate)
        .build()?;
    encoder.encode_bytes(src.as_ref(), SilkFormat::from_tencent(tencent))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;
    use std::time::Duration;

    use super::*;

    fn assert_send<T: Send>() {}

    fn sine_wave(sample_rate: i32, duration_ms: usize, freq_hz: f32) -> Vec<i16> {
        let count = sample_rate as usize * duration_ms / 1000;
        (0..count)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                ((TAU * freq_hz * t).sin() * 12_000.0) as i16
            })
            .collect()
    }

    fn samples_to_s16le(samples: &[i16]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn encoder_and_decoder_are_send() {
        assert_send::<SilkEncoder>();
        assert_send::<SilkDecoder>();
    }

    #[test]
    fn sdk_version_is_non_empty() {
        assert!(!sdk_version().is_empty());
    }

    #[test]
    fn roundtrip_standard_and_tencent_formats() {
        for &sample_rate in &[8_000, 16_000, 24_000] {
            let pcm = sine_wave(sample_rate, 200, 440.0);
            let mut encoder = SilkEncoder::builder()
                .sample_rate(sample_rate)
                .bit_rate(24_000)
                .build()
                .unwrap();
            let mut decoder = SilkDecoder::builder()
                .output_sample_rate(sample_rate)
                .build()
                .unwrap();

            for format in [SilkFormat::Standard, SilkFormat::Tencent] {
                let encoded = encoder.encode(&pcm, format).unwrap();
                assert!(is_silk(&encoded));

                let info = inspect_silk(&encoded).unwrap();
                assert_eq!(info.format, format);
                assert_eq!(info.frame_count, 10);
                assert_eq!(info.packet_count, 10);
                assert_eq!(info.duration, Duration::from_millis(200));

                let decoded = decoder.decode(&encoded).unwrap();
                assert_eq!(decoded.len(), pcm.len());
            }
        }
    }

    #[test]
    fn encode_bytes_matches_encode_samples() {
        let pcm = sine_wave(24_000, 120, 660.0);
        let pcm_bytes = samples_to_s16le(&pcm);

        let mut encoder = SilkEncoder::builder().build().unwrap();
        let from_samples = encoder.encode(&pcm, SilkFormat::Tencent).unwrap();
        let from_bytes = encoder
            .encode_bytes(&pcm_bytes, SilkFormat::Tencent)
            .unwrap();
        assert_eq!(from_samples, from_bytes);

        let convenience = encode_silk(&pcm_bytes, 24_000, 24_000, true).unwrap();
        assert_eq!(convenience, from_bytes);

        let decoded_bytes = decode_silk(&convenience, 24_000).unwrap();
        assert_eq!(decoded_bytes.len(), pcm_bytes.len());
    }

    #[test]
    fn tail_policies_behave_as_documented() {
        // 24 kHz -> 480 samples per 20 ms frame. 600 samples = 1 full frame + 120 trailing samples.
        let pcm = sine_wave(24_000, 25, 440.0);
        assert_eq!(pcm.len(), 600);

        let mut drop_enc = SilkEncoder::builder()
            .tail_policy(TailPolicy::Drop)
            .build()
            .unwrap();
        let dropped = drop_enc.encode(&pcm, SilkFormat::Standard).unwrap();
        assert_eq!(inspect_silk(&dropped).unwrap().frame_count, 1);

        let mut reject_enc = SilkEncoder::builder()
            .tail_policy(TailPolicy::Reject)
            .build()
            .unwrap();
        assert_eq!(
            reject_enc.encode(&pcm, SilkFormat::Standard),
            Err(SilkError::InvalidPcmLength)
        );

        let mut pad_enc = SilkEncoder::builder()
            .tail_policy(TailPolicy::PadWithSilence)
            .build()
            .unwrap();
        let padded = pad_enc.encode(&pcm, SilkFormat::Standard).unwrap();
        assert_eq!(inspect_silk(&padded).unwrap().frame_count, 2);

        // Verify bytes path obeys TailPolicy::PadWithSilence identically.
        let pcm_bytes = samples_to_s16le(&pcm);
        let padded_bytes = pad_enc
            .encode_bytes(&pcm_bytes, SilkFormat::Standard)
            .unwrap();
        assert_eq!(padded, padded_bytes);
    }

    #[test]
    fn buffer_reuse_appends_cleanly() {
        let pcm = sine_wave(24_000, 60, 500.0);
        let mut encoder = SilkEncoder::builder().build().unwrap();
        let mut decoder = SilkDecoder::builder().build().unwrap();

        let mut silk_buf = Vec::new();
        encoder
            .encode_into(&pcm, SilkFormat::Tencent, &mut silk_buf)
            .unwrap();
        let first_len = silk_buf.len();

        let mut pcm_out = Vec::new();
        decoder.decode_into(&silk_buf, &mut pcm_out).unwrap();
        assert_eq!(pcm_out.len(), pcm.len());

        silk_buf.clear();
        encoder
            .encode_into(&pcm, SilkFormat::Tencent, &mut silk_buf)
            .unwrap();
        assert_eq!(silk_buf.len(), first_len);
    }

    #[test]
    fn validation_and_error_paths() {
        // Unsupported sample rates are rejected at build time for both encoder and decoder.
        assert!(matches!(
            SilkEncoder::builder().sample_rate(10_000).build(),
            Err(SilkError::InvalidConfiguration)
        ));
        assert!(matches!(
            SilkDecoder::builder().output_sample_rate(10_000).build(),
            Err(SilkError::InvalidConfiguration)
        ));

        // Odd byte count fails immediately.
        let mut encoder = SilkEncoder::builder().build().unwrap();
        assert_eq!(
            encoder.encode_bytes(&[0u8; 3], SilkFormat::Standard),
            Err(SilkError::InvalidPcmLength)
        );

        // Invalid header & truncated payload.
        assert!(!is_silk(b"not silk"));
        let mut decoder = SilkDecoder::builder().build().unwrap();
        assert_eq!(decoder.decode(b"not silk"), Err(SilkError::InvalidHeader));
        assert_eq!(
            inspect_silk(b"#!SILK_V3\x05\x00\x01\x02"),
            Err(SilkError::TruncatedPayload)
        );
    }
}
