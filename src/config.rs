use crate::error::SilkError;

/// Standard SILK v3 stream header.
pub const SILK_HEADER: &[u8] = b"#!SILK_V3";

/// Leading byte prepended to Tencent/WeChat/QQ SILK streams.
pub const TENCENT_PREFIX: u8 = 0x02;

/// Duration of one SILK internal frame in milliseconds.
pub const FRAME_DURATION_MS: u64 = 20;

/// Maximum encoded packet size (`MAX_BYTES_PER_FRAME * MAX_INPUT_FRAMES = 250 * 5`).
pub const MAX_PAYLOAD_BYTES: usize = 1250;

/// Maximum internal 20 ms frames per SILK packet.
pub const MAX_INTERNAL_FRAMES: usize = 5;

/// Sample rates supported by the SILK SDK API (Hz).
pub const SUPPORTED_SAMPLE_RATES: &[i32] = &[8_000, 12_000, 16_000, 24_000, 32_000, 44_100, 48_000];

/// SILK stream container format.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SilkFormat {
    /// Standard `#!SILK_V3` stream terminated by a `-1i16` length marker.
    #[default]
    Standard,
    /// Tencent/QQ/WeChat stream prefixed with `0x02` and without a trailing `-1i16` marker.
    Tencent,
}

impl SilkFormat {
    /// Constructs a [`SilkFormat`] from the legacy `tencent` boolean flag.
    #[inline]
    pub const fn from_tencent(tencent: bool) -> Self {
        if tencent {
            Self::Tencent
        } else {
            Self::Standard
        }
    }

    /// Returns `true` if this format is [`SilkFormat::Tencent`].
    #[inline]
    pub const fn is_tencent(self) -> bool {
        matches!(self, Self::Tencent)
    }
}

/// How trailing PCM samples shorter than a 20 ms frame are handled during encoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TailPolicy {
    /// Silently drop trailing incomplete frame samples.
    #[default]
    Drop,
    /// Return [`SilkError::InvalidPcmLength`] if the input is not frame-aligned.
    Reject,
    /// Pad the final incomplete frame with zero samples (silence).
    PadWithSilence,
}

pub(crate) fn validate_sample_rate(sample_rate: i32) -> Result<(), SilkError> {
    if SUPPORTED_SAMPLE_RATES.contains(&sample_rate) {
        Ok(())
    } else {
        Err(SilkError::InvalidConfiguration)
    }
}

pub(crate) fn validate_encoder_config(
    sample_rate: i32,
    bit_rate: i32,
    complexity: i32,
) -> Result<(), SilkError> {
    validate_sample_rate(sample_rate)?;
    if !(5_000..=100_000).contains(&bit_rate) || !(0..=2).contains(&complexity) {
        return Err(SilkError::InvalidConfiguration);
    }
    Ok(())
}

pub(crate) fn frame_samples(sample_rate: i32) -> Result<usize, SilkError> {
    let rate = u64::try_from(sample_rate).map_err(|_| SilkError::InvalidConfiguration)?;
    usize::try_from(
        rate.checked_mul(FRAME_DURATION_MS)
            .and_then(|v| v.checked_div(1000))
            .ok_or(SilkError::InvalidConfiguration)?,
    )
    .map_err(|_| SilkError::InvalidConfiguration)
}

/// Strips the optional Tencent prefix and validates `#!SILK_V3`, returning `(format, packet_data)`.
pub(crate) fn parse_stream_header(data: &[u8]) -> Result<(SilkFormat, &[u8]), SilkError> {
    let (format, rest) = if let Some(stripped) = data.strip_prefix(&[TENCENT_PREFIX]) {
        (SilkFormat::Tencent, stripped)
    } else {
        (SilkFormat::Standard, data)
    };
    let packets = rest
        .strip_prefix(SILK_HEADER)
        .ok_or(SilkError::InvalidHeader)?;
    Ok((format, packets))
}
