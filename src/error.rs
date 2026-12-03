use thiserror::Error;

/// Errors returned by SILK encoding, decoding, and container inspection operations.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum SilkError {
    #[error("invalid encoder or decoder configuration")]
    InvalidConfiguration,
    #[error("SDK state allocation failed")]
    AllocationFailed,
    #[error("invalid PCM input length")]
    InvalidPcmLength,
    #[error("invalid SILK stream header")]
    InvalidHeader,
    #[error("invalid SILK packet length")]
    InvalidPacketLength,
    #[error("truncated SILK packet payload")]
    TruncatedPayload,
    #[error("encoded packet payload exceeds maximum size")]
    EncPayloadTooLarge,
    #[error("too many internal decoder frames in packet")]
    TooManyInternalFrames,
    #[error("SDK error: invalid number of input samples")]
    EncInputInvalidNoOfSamples,
    #[error("SDK error: unsupported encoder sampling frequency")]
    EncFsNotSupported,
    #[error("SDK error: unsupported encoder packet size")]
    EncPacketSizeNotSupported,
    #[error("SDK error: encoder payload buffer too short")]
    EncPayloadBufTooShort,
    #[error("SDK error: invalid packet loss rate")]
    EncInvalidLossRate,
    #[error("SDK error: invalid complexity setting")]
    EncInvalidComplexitySetting,
    #[error("SDK error: invalid in-band FEC setting")]
    EncInvalidInbandFecSetting,
    #[error("SDK error: invalid DTX setting")]
    EncInvalidDtxSetting,
    #[error("SDK error: encoder internal error")]
    EncInternalError,
    #[error("SDK error: unsupported decoder sampling frequency")]
    DecInvalidSamplingFrequency,
    #[error("SDK error: decoder payload too large")]
    DecPayloadTooLarge,
    #[error("SDK error: corrupt decoder payload")]
    DecPayloadError,
    #[error("SDK error: unknown code {0}")]
    Other(i32),
}

impl From<i32> for SilkError {
    fn from(code: i32) -> Self {
        match code {
            -1 => Self::EncInputInvalidNoOfSamples,
            -2 => Self::EncFsNotSupported,
            -3 => Self::EncPacketSizeNotSupported,
            -4 => Self::EncPayloadBufTooShort,
            -5 => Self::EncInvalidLossRate,
            -6 => Self::EncInvalidComplexitySetting,
            -7 => Self::EncInvalidInbandFecSetting,
            -8 => Self::EncInvalidDtxSetting,
            -9 => Self::EncInternalError,
            -10 => Self::DecInvalidSamplingFrequency,
            -11 => Self::DecPayloadTooLarge,
            -12 => Self::DecPayloadError,
            _ => Self::Other(code),
        }
    }
}
