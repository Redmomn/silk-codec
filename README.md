# silk-codec

Safe, lightweight Rust bindings for the SILK v3 speech codec (`SILK_SDK_SRC_FIX_v1.0.9`).

## Features

- Pure SILK v3 encoding, decoding, and container/TOC metadata inspection (`inspect_silk`, `is_silk`)
- Supports both standard `#!SILK_V3` streams and Tencent (`0x02` prefix) streams via `SilkFormat`
- Zero external C dependencies beyond the bundled SILK SDK (no FFmpeg, no `libc` runtime dependency)
- `SilkEncoder` and `SilkDecoder` implement `Send` and reuse internal SDK state and scratch buffers

## Usage

```rust
use silk_codec::{SilkDecoder, SilkEncoder, SilkFormat, TailPolicy, inspect_silk};

let pcm = vec![0i16; 24_000 / 50 * 10]; // 200 ms of mono 24 kHz PCM

let mut encoder = SilkEncoder::builder()
    .sample_rate(24_000)
    .bit_rate(24_000)
    .tail_policy(TailPolicy::PadWithSilence)
    .build()?;
let silk = encoder.encode(&pcm, SilkFormat::Tencent)?;

let info = inspect_silk(&silk)?;
println!("frames={}, duration={:?}", info.frame_count, info.duration);

let mut decoder = SilkDecoder::builder()
    .output_sample_rate(24_000)
    .build()?;
let decoded = decoder.decode(&silk)?;
```

Convenience helpers for `s16le` byte slices are also provided:

```rust
let silk = silk_codec::encode_silk(&pcm_s16le, 24_000, 24_000, true)?;
let pcm_s16le = silk_codec::decode_silk(&silk, 24_000)?;
```

## References

- [go-silk](https://github.com/wdvxdr1123/go-silk)
- [silk-rs](https://github.com/lz1998/silk-rs)
