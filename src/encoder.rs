use crate::config::{
    MAX_PAYLOAD_BYTES, SILK_HEADER, SilkFormat, TENCENT_PREFIX, TailPolicy, frame_samples,
    validate_encoder_config,
};
use crate::error::SilkError;
use crate::ffi::{EncoderState, bindings as sdk, sdk_check};

/// Builder for configuring and constructing a [`SilkEncoder`].
#[derive(Clone, Debug)]
pub struct EncoderBuilder {
    sample_rate: i32,
    bit_rate: i32,
    tail_policy: TailPolicy,
    complexity: i32,
    use_in_band_fec: bool,
    use_dtx: bool,
}

impl Default for EncoderBuilder {
    fn default() -> Self {
        Self {
            sample_rate: 24_000,
            bit_rate: 24_000,
            tail_policy: TailPolicy::Drop,
            complexity: 2,
            use_in_band_fec: false,
            use_dtx: false,
        }
    }
}

impl EncoderBuilder {
    /// Sets the input PCM sample rate in Hz (default: `24_000`).
    pub fn sample_rate(mut self, sample_rate: i32) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    /// Sets the target bit rate in bits per second, within `5_000..=100_000` (default: `24_000`).
    pub fn bit_rate(mut self, bit_rate: i32) -> Self {
        self.bit_rate = bit_rate;
        self
    }

    /// Sets how trailing PCM samples shorter than 20 ms are handled (default: [`TailPolicy::Drop`]).
    pub fn tail_policy(mut self, tail_policy: TailPolicy) -> Self {
        self.tail_policy = tail_policy;
        self
    }

    /// Sets encoder complexity in `0..=2` (default: `2`).
    pub fn complexity(mut self, complexity: i32) -> Self {
        self.complexity = complexity;
        self
    }

    /// Enables or disables in-band forward error correction (default: `false`).
    pub fn use_in_band_fec(mut self, enabled: bool) -> Self {
        self.use_in_band_fec = enabled;
        self
    }

    /// Enables or disables discontinuous transmission (default: `false`).
    pub fn use_dtx(mut self, enabled: bool) -> Self {
        self.use_dtx = enabled;
        self
    }

    /// Validates configuration and constructs a [`SilkEncoder`].
    pub fn build(self) -> Result<SilkEncoder, SilkError> {
        validate_encoder_config(self.sample_rate, self.bit_rate, self.complexity)?;
        let frame_samples = frame_samples(self.sample_rate)?;
        SilkEncoder::new(self, frame_samples)
    }
}

/// Reusable SILK v3 encoder.
///
/// `SilkEncoder` owns its C SDK state and scratch buffers, implements [`Send`],
/// and can be reused across multiple [`encode`](Self::encode) calls without reallocating SDK state.
pub struct SilkEncoder {
    state: EncoderState,
    sample_rate: i32,
    bit_rate: i32,
    tail_policy: TailPolicy,
    complexity: i32,
    use_in_band_fec: bool,
    use_dtx: bool,
    frame_samples: usize,
    payload: Vec<u8>,
    frame_scratch: Vec<i16>,
}

impl SilkEncoder {
    /// Returns an [`EncoderBuilder`] with default settings (24 kHz, 24 kbps, complexity 2).
    pub fn builder() -> EncoderBuilder {
        EncoderBuilder::default()
    }

    fn new(builder: EncoderBuilder, frame_samples: usize) -> Result<Self, SilkError> {
        Ok(Self {
            state: EncoderState::new()?,
            sample_rate: builder.sample_rate,
            bit_rate: builder.bit_rate,
            tail_policy: builder.tail_policy,
            complexity: builder.complexity,
            use_in_band_fec: builder.use_in_band_fec,
            use_dtx: builder.use_dtx,
            frame_samples,
            payload: vec![0; MAX_PAYLOAD_BYTES],
            frame_scratch: vec![0; frame_samples],
        })
    }

    /// Returns the configured input sample rate in Hz.
    #[inline]
    pub fn sample_rate(&self) -> i32 {
        self.sample_rate
    }

    /// Returns the number of PCM samples per 20 ms frame.
    #[inline]
    pub fn frame_samples(&self) -> usize {
        self.frame_samples
    }

    /// Encodes 16-bit signed mono PCM samples into a newly allocated SILK stream.
    pub fn encode(&mut self, pcm: &[i16], format: SilkFormat) -> Result<Vec<u8>, SilkError> {
        let mut out = Vec::with_capacity(self.estimate_output_capacity(pcm.len()));
        self.encode_into(pcm, format, &mut out)?;
        Ok(out)
    }

    /// Encodes 16-bit signed mono PCM samples and appends the SILK stream to `out`.
    pub fn encode_into(
        &mut self,
        pcm: &[i16],
        format: SilkFormat,
        out: &mut Vec<u8>,
    ) -> Result<(), SilkError> {
        let chunks = pcm.chunks_exact(self.frame_samples);
        let remainder = chunks.remainder();
        if !remainder.is_empty() && self.tail_policy == TailPolicy::Reject {
            return Err(SilkError::InvalidPcmLength);
        }

        self.reset()?;
        out.reserve(self.estimate_output_capacity(pcm.len()));
        write_header(out, format);

        let control = self.enc_control();
        for frame in chunks {
            encode_frame(&self.state, &control, frame, &mut self.payload, out)?;
        }

        if !remainder.is_empty() && self.tail_policy == TailPolicy::PadWithSilence {
            self.frame_scratch[..remainder.len()].copy_from_slice(remainder);
            self.frame_scratch[remainder.len()..].fill(0);
            encode_frame(
                &self.state,
                &control,
                &self.frame_scratch,
                &mut self.payload,
                out,
            )?;
        }

        write_trailer(out, format);
        Ok(())
    }

    /// Encodes little-endian signed 16-bit mono PCM bytes (`s16le`) into a newly allocated SILK stream.
    pub fn encode_bytes(
        &mut self,
        pcm_s16le: &[u8],
        format: SilkFormat,
    ) -> Result<Vec<u8>, SilkError> {
        let mut out = Vec::with_capacity(self.estimate_output_capacity(pcm_s16le.len() / 2));
        self.encode_bytes_into(pcm_s16le, format, &mut out)?;
        Ok(out)
    }

    /// Encodes little-endian signed 16-bit mono PCM bytes (`s16le`) and appends the SILK stream to `out`.
    ///
    /// Samples are unpacked frame-by-frame into an internal scratch buffer without copying the entire input.
    pub fn encode_bytes_into(
        &mut self,
        pcm_s16le: &[u8],
        format: SilkFormat,
        out: &mut Vec<u8>,
    ) -> Result<(), SilkError> {
        if !pcm_s16le.len().is_multiple_of(2) {
            return Err(SilkError::InvalidPcmLength);
        }

        let frame_bytes = self.frame_samples * 2;
        let chunks = pcm_s16le.chunks_exact(frame_bytes);
        let remainder = chunks.remainder();
        if !remainder.is_empty() && self.tail_policy == TailPolicy::Reject {
            return Err(SilkError::InvalidPcmLength);
        }

        self.reset()?;
        out.reserve(self.estimate_output_capacity(pcm_s16le.len() / 2));
        write_header(out, format);

        let control = self.enc_control();
        for chunk in chunks {
            unpack_s16le_into(chunk, &mut self.frame_scratch);
            encode_frame(
                &self.state,
                &control,
                &self.frame_scratch,
                &mut self.payload,
                out,
            )?;
        }

        if !remainder.is_empty() && self.tail_policy == TailPolicy::PadWithSilence {
            let rem_samples = remainder.len() / 2;
            unpack_s16le_into(remainder, &mut self.frame_scratch[..rem_samples]);
            self.frame_scratch[rem_samples..].fill(0);
            encode_frame(
                &self.state,
                &control,
                &self.frame_scratch,
                &mut self.payload,
                out,
            )?;
        }

        write_trailer(out, format);
        Ok(())
    }

    fn enc_control(&self) -> sdk::SKP_SILK_SDK_EncControlStruct {
        sdk::SKP_SILK_SDK_EncControlStruct {
            API_sampleRate: self.sample_rate,
            maxInternalSampleRate: 24_000,
            packetSize: self.frame_samples as i32,
            bitRate: self.bit_rate,
            packetLossPercentage: 0,
            complexity: self.complexity,
            useInBandFEC: i32::from(self.use_in_band_fec),
            useDTX: i32::from(self.use_dtx),
        }
    }

    fn estimate_output_capacity(&self, sample_count: usize) -> usize {
        let frames = sample_count.div_ceil(self.frame_samples);
        let avg_bytes_per_frame = (self.bit_rate as usize / 8) / 50 + 8;
        SILK_HEADER.len() + 3 + frames.saturating_mul(avg_bytes_per_frame)
    }

    fn reset(&mut self) -> Result<(), SilkError> {
        let mut status = sdk::SKP_SILK_SDK_EncControlStruct {
            API_sampleRate: 0,
            maxInternalSampleRate: 0,
            packetSize: 0,
            bitRate: 0,
            packetLossPercentage: 0,
            complexity: 0,
            useInBandFEC: 0,
            useDTX: 0,
        };
        sdk_check(unsafe { sdk::SKP_Silk_SDK_InitEncoder(self.state.as_ptr(), &mut status) })
    }
}

#[inline]
fn write_header(out: &mut Vec<u8>, format: SilkFormat) {
    if format.is_tencent() {
        out.push(TENCENT_PREFIX);
    }
    out.extend_from_slice(SILK_HEADER);
}

#[inline]
fn write_trailer(out: &mut Vec<u8>, format: SilkFormat) {
    if !format.is_tencent() {
        out.extend_from_slice(&(-1i16).to_le_bytes());
    }
}

#[inline]
fn unpack_s16le_into(bytes: &[u8], dst: &mut [i16]) {
    let (pairs, _) = bytes.as_chunks::<2>();
    for (slot, &[low, high]) in dst.iter_mut().zip(pairs) {
        *slot = i16::from_le_bytes([low, high]);
    }
}

fn encode_frame(
    state: &EncoderState,
    control: &sdk::SKP_SILK_SDK_EncControlStruct,
    frame: &[i16],
    payload: &mut [u8],
    out: &mut Vec<u8>,
) -> Result<(), SilkError> {
    let mut payload_size = payload.len() as i16;
    sdk_check(unsafe {
        sdk::SKP_Silk_SDK_Encode(
            state.as_ptr(),
            control,
            frame.as_ptr(),
            frame.len() as i32,
            payload.as_mut_ptr(),
            &mut payload_size,
        )
    })?;

    let payload_size = usize::try_from(payload_size).map_err(|_| SilkError::InvalidPacketLength)?;
    if payload_size > MAX_PAYLOAD_BYTES {
        return Err(SilkError::EncPayloadTooLarge);
    }
    let len = u16::try_from(payload_size).map_err(|_| SilkError::InvalidPacketLength)?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&payload[..payload_size]);
    Ok(())
}
