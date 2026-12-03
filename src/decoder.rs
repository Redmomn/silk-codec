use crate::config::{
    MAX_INTERNAL_FRAMES, MAX_PAYLOAD_BYTES, frame_samples, parse_stream_header,
    validate_sample_rate,
};
use crate::error::SilkError;
use crate::ffi::{DecoderState, bindings as sdk, sdk_check};

/// Builder for configuring and constructing a [`SilkDecoder`].
#[derive(Clone, Debug)]
pub struct DecoderBuilder {
    output_sample_rate: i32,
}

impl Default for DecoderBuilder {
    fn default() -> Self {
        Self {
            output_sample_rate: 24_000,
        }
    }
}

impl DecoderBuilder {
    /// Sets the output PCM sample rate in Hz (default: `24_000`).
    ///
    /// Must be one of [`SUPPORTED_SAMPLE_RATES`](crate::SUPPORTED_SAMPLE_RATES).
    pub fn output_sample_rate(mut self, sample_rate: i32) -> Self {
        self.output_sample_rate = sample_rate;
        self
    }

    /// Validates configuration and constructs a [`SilkDecoder`].
    pub fn build(self) -> Result<SilkDecoder, SilkError> {
        validate_sample_rate(self.output_sample_rate)?;
        let scratch_len = frame_samples(self.output_sample_rate)?;
        Ok(SilkDecoder::new(
            self.output_sample_rate,
            DecoderState::new()?,
            scratch_len,
        ))
    }
}

/// Reusable SILK v3 decoder.
///
/// `SilkDecoder` owns its C SDK state and scratch buffer, implements [`Send`],
/// and can be reused across multiple [`decode`](Self::decode) calls without reallocating SDK state.
pub struct SilkDecoder {
    state: DecoderState,
    output_sample_rate: i32,
    scratch: Vec<i16>,
}

impl SilkDecoder {
    /// Returns a [`DecoderBuilder`] with default settings (24 kHz output).
    pub fn builder() -> DecoderBuilder {
        DecoderBuilder::default()
    }

    fn new(output_sample_rate: i32, state: DecoderState, scratch_len: usize) -> Self {
        Self {
            state,
            output_sample_rate,
            scratch: vec![0; scratch_len],
        }
    }

    /// Returns the configured output sample rate in Hz.
    #[inline]
    pub fn output_sample_rate(&self) -> i32 {
        self.output_sample_rate
    }

    /// Decodes a SILK v3 stream (standard or Tencent format) into 16-bit signed mono PCM samples.
    pub fn decode(&mut self, silk: &[u8]) -> Result<Vec<i16>, SilkError> {
        let mut out = Vec::new();
        self.decode_into(silk, &mut out)?;
        Ok(out)
    }

    /// Decodes a SILK v3 stream and appends 16-bit signed mono PCM samples to `out`.
    pub fn decode_into(&mut self, silk: &[u8], out: &mut Vec<i16>) -> Result<(), SilkError> {
        self.decode_with(silk, |samples| out.extend_from_slice(samples))
    }

    /// Decodes a SILK v3 stream into little-endian signed 16-bit mono PCM bytes (`s16le`).
    pub fn decode_bytes(&mut self, silk: &[u8]) -> Result<Vec<u8>, SilkError> {
        let mut out = Vec::new();
        self.decode_bytes_into(silk, &mut out)?;
        Ok(out)
    }

    /// Decodes a SILK v3 stream and appends `s16le` mono PCM bytes to `out` without an intermediate `Vec<i16>`.
    pub fn decode_bytes_into(&mut self, silk: &[u8], out: &mut Vec<u8>) -> Result<(), SilkError> {
        self.decode_with(silk, |samples| {
            out.reserve(samples.len() * 2);
            for &sample in samples {
                out.extend_from_slice(&sample.to_le_bytes());
            }
        })
    }

    fn decode_with<F>(&mut self, silk: &[u8], mut on_samples: F) -> Result<(), SilkError>
    where
        F: FnMut(&[i16]),
    {
        let (_, mut src) = parse_stream_header(silk)?;
        self.reset()?;

        let mut control = sdk::SKP_SILK_SDK_DecControlStruct {
            API_sampleRate: self.output_sample_rate,
            frameSize: 0,
            framesPerPacket: 1,
            moreInternalDecoderFrames: 0,
            inBandFECOffset: 0,
        };

        while !src.is_empty() {
            if src.len() < 2 {
                return Err(SilkError::TruncatedPayload);
            }
            let length = i16::from_le_bytes([src[0], src[1]]);
            src = &src[2..];
            if length == -1 {
                break;
            }
            if length < 0 {
                return Err(SilkError::InvalidPacketLength);
            }

            let length = length as usize;
            if length > MAX_PAYLOAD_BYTES {
                return Err(SilkError::DecPayloadTooLarge);
            }
            if src.len() < length {
                return Err(SilkError::TruncatedPayload);
            }

            let payload = &src[..length];
            src = &src[length..];

            let mut frames = 0;
            loop {
                if frames >= MAX_INTERNAL_FRAMES {
                    return Err(SilkError::TooManyInternalFrames);
                }

                let mut sample_count = self.scratch.len() as i16;
                sdk_check(unsafe {
                    sdk::SKP_Silk_SDK_Decode(
                        self.state.as_ptr(),
                        &mut control,
                        0,
                        payload.as_ptr(),
                        payload.len() as i32,
                        self.scratch.as_mut_ptr(),
                        &mut sample_count,
                    )
                })?;

                let sample_count =
                    usize::try_from(sample_count).map_err(|_| SilkError::DecPayloadError)?;
                if sample_count > self.scratch.len() {
                    return Err(SilkError::DecPayloadError);
                }
                on_samples(&self.scratch[..sample_count]);

                frames += 1;
                if control.moreInternalDecoderFrames == 0 {
                    break;
                }
            }
        }

        Ok(())
    }

    fn reset(&mut self) -> Result<(), SilkError> {
        sdk_check(unsafe { sdk::SKP_Silk_SDK_InitDecoder(self.state.as_ptr()) })
    }
}
