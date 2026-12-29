//! Only the worker binary links the native SDK.
use crate::wire::MAX_TEXT;
use std::ffi::c_void;
use std::ptr::NonNull;
use yantrik_hearing::Error;
use zeroize::Zeroizing;

unsafe extern "C" {
    fn hearing_open() -> *mut c_void;
    fn hearing_close(model: *mut c_void);
    fn hearing_decode(
        model: *mut c_void,
        pcm: *const f32,
        n: i32,
        out: *mut u8,
        cap: usize,
    ) -> usize;
}

pub(super) struct Parakeet(NonNull<c_void>);

impl Parakeet {
    pub(super) fn load() -> Result<Self, Error> {
        // SAFETY: no arguments, one owned handle or null.
        NonNull::new(unsafe { hearing_open() })
            .map(Self)
            .ok_or(Error::Unavailable)
    }

    pub(super) fn decode(&mut self, samples: &[f32]) -> Result<String, Error> {
        let mut text = Zeroizing::new([0u8; MAX_TEXT]);
        let count = i32::try_from(samples.len()).map_err(|_| Error::Invalid)?;
        // SAFETY: the handle is exclusively borrowed, both slices outlive the
        // call. The shim destroys its stream before returning.
        let n = unsafe {
            hearing_decode(
                self.0.as_ptr(),
                samples.as_ptr(),
                count,
                text.as_mut_ptr(),
                text.len(),
            )
        };
        if n == 0 || n > text.len() {
            return Err(Error::Invalid);
        }
        std::str::from_utf8(&text[..n])
            .map(str::to_owned)
            .map_err(|_| Error::Invalid)
    }
}
impl Drop for Parakeet {
    fn drop(&mut self) {
        // SAFETY: sole owner, no live streams.
        unsafe { hearing_close(self.0.as_ptr()) };
    }
}
