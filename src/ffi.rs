use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use crate::error::SilkError;

#[allow(
    dead_code,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals
)]
pub(crate) mod bindings {
    include!(concat!(env!("OUT_DIR"), "/silk_bindings.rs"));
}

const STATE_ALIGN: usize = align_of::<u128>();

struct AlignedState {
    ptr: NonNull<u8>,
    layout: Layout,
}

// SAFETY: SILK SDK encoder and decoder state buffers are self-contained opaque
// allocations without thread-local state. Callers only mutate them via `&mut self`.
unsafe impl Send for AlignedState {}

impl AlignedState {
    fn new(size: i32) -> Result<Self, SilkError> {
        let size = usize::try_from(size)
            .ok()
            .filter(|&s| s > 0)
            .ok_or(SilkError::AllocationFailed)?;
        let layout =
            Layout::from_size_align(size, STATE_ALIGN).map_err(|_| SilkError::AllocationFailed)?;
        // SAFETY: `layout.size() > 0` is guaranteed above and `STATE_ALIGN` is a power of two.
        let ptr =
            NonNull::new(unsafe { alloc_zeroed(layout) }).ok_or(SilkError::AllocationFailed)?;
        Ok(Self { ptr, layout })
    }

    #[inline]
    fn as_ptr(&self) -> *mut c_void {
        self.ptr.as_ptr().cast::<c_void>()
    }
}

impl Drop for AlignedState {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was allocated with `alloc_zeroed(self.layout)` in `AlignedState::new`.
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

pub(crate) struct EncoderState(AlignedState);

impl EncoderState {
    pub(crate) fn new() -> Result<Self, SilkError> {
        let mut size = 0;
        sdk_check(unsafe { bindings::SKP_Silk_SDK_Get_Encoder_Size(&mut size) })?;
        Ok(Self(AlignedState::new(size)?))
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

pub(crate) struct DecoderState(AlignedState);

impl DecoderState {
    pub(crate) fn new() -> Result<Self, SilkError> {
        let mut size = 0;
        sdk_check(unsafe { bindings::SKP_Silk_SDK_Get_Decoder_Size(&mut size) })?;
        Ok(Self(AlignedState::new(size)?))
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

#[inline]
pub(crate) fn sdk_check(code: i32) -> Result<(), SilkError> {
    if code == 0 {
        Ok(())
    } else {
        Err(SilkError::from(code))
    }
}

/// Returns the underlying SILK SDK version string.
pub fn sdk_version() -> &'static str {
    // SAFETY: `SKP_Silk_SDK_get_version` returns a pointer to a static NUL-terminated ASCII string.
    let ptr = unsafe { bindings::SKP_Silk_SDK_get_version() };
    if ptr.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("")
}
