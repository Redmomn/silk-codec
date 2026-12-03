use std::mem::MaybeUninit;
use std::time::Duration;

use crate::config::{
    FRAME_DURATION_MS, MAX_INTERNAL_FRAMES, MAX_PAYLOAD_BYTES, SilkFormat, parse_stream_header,
};
use crate::error::SilkError;
use crate::ffi::bindings as sdk;

/// Parsed metadata of a SILK v3 stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SilkInfo {
    /// Detected container format ([`SilkFormat::Standard`] or [`SilkFormat::Tencent`]).
    pub format: SilkFormat,
    /// Number of length-prefixed SILK packets in the stream.
    pub packet_count: usize,
    /// Total number of 20 ms internal frames across all packets.
    pub frame_count: usize,
    /// Internal sampling frequency reported by the first non-DTX packet TOC, in Hz.
    pub internal_sample_rate_hz: Option<i32>,
    /// Exact stream duration (`frame_count * 20 ms`).
    pub duration: Duration,
}

/// Returns `true` if `data` starts with a valid standard or Tencent SILK v3 header.
#[inline]
pub fn is_silk(data: &[u8]) -> bool {
    parse_stream_header(data).is_ok()
}

/// Inspects a SILK v3 stream without full PCM synthesis, returning format, frame counts, and duration.
///
/// Uses `SKP_Silk_SDK_get_TOC` per packet so multi-frame packets (40/60/80/100 ms) are counted accurately.
pub fn inspect_silk(data: &[u8]) -> Result<SilkInfo, SilkError> {
    let (format, mut src) = parse_stream_header(data)?;

    let mut packet_count = 0usize;
    let mut frame_count = 0usize;
    let mut internal_sample_rate_hz = None;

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
        packet_count += 1;

        if payload.is_empty() {
            // DTX comfort-noise frame represents one 20 ms frame.
            frame_count += 1;
            continue;
        }

        let mut toc = MaybeUninit::<sdk::SKP_Silk_TOC_struct>::zeroed();
        // SAFETY: `payload` is non-empty and valid for `payload.len()` bytes; `toc` is valid writable memory.
        let toc = unsafe {
            sdk::SKP_Silk_SDK_get_TOC(payload.as_ptr(), payload.len() as i32, toc.as_mut_ptr());
            toc.assume_init()
        };

        if toc.corrupt != 0
            || toc.framesInPacket <= 0
            || toc.framesInPacket as usize > MAX_INTERNAL_FRAMES
        {
            return Err(SilkError::DecPayloadError);
        }

        frame_count += toc.framesInPacket as usize;
        if internal_sample_rate_hz.is_none() && toc.fs_kHz > 0 {
            internal_sample_rate_hz = Some(toc.fs_kHz * 1000);
        }
    }

    let duration_ms = u64::try_from(frame_count)
        .ok()
        .and_then(|frames| frames.checked_mul(FRAME_DURATION_MS))
        .ok_or(SilkError::InvalidPacketLength)?;

    Ok(SilkInfo {
        format,
        packet_count,
        frame_count,
        internal_sample_rate_hz,
        duration: Duration::from_millis(duration_ms),
    })
}
