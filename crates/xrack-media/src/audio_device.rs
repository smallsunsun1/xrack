use crate::MediaError;
#[cfg(feature = "ffmpeg")]
use crate::ff::XrackAudioDevice;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};
#[cfg(not(feature = "ffmpeg"))]
use xrack_audio_sys::XrackAudioDevice;

pub(crate) const PLAYBACK_CHANNELS: usize = 2;

pub(crate) struct AudioDevice<T> {
    handle: NonNull<XrackAudioDevice>,
    close: unsafe extern "C" fn(*mut XrackAudioDevice),
    pub(crate) state: Arc<T>,
}

impl<T: Send + Sync> AudioDevice<T> {
    pub(crate) fn open(
        state: Arc<T>,
        render: unsafe extern "C" fn(*mut c_void, *mut f32, u32, u32),
    ) -> Result<Self, MediaError> {
        #[cfg(feature = "ffmpeg")]
        let (open, close) = {
            crate::native::load().map_err(|error| MediaError(error.into()))?;
            let api = crate::native::api();
            let (Some(open), Some(close)) = (api.xr_audio_open, api.xr_audio_close) else {
                return Err(MediaError(
                    "the media library does not provide audio output".into(),
                ));
            };
            (open, close)
        };
        #[cfg(not(feature = "ffmpeg"))]
        let (open, close) = (
            xrack_audio_sys::xr_audio_open,
            xrack_audio_sys::xr_audio_close,
        );

        // The callback state stays alive until close has joined the device.
        let handle = unsafe { open(Some(render), Arc::as_ptr(&state).cast_mut().cast()) };
        let handle = NonNull::new(handle)
            .ok_or_else(|| MediaError("no audio output device is available".into()))?;
        Ok(Self {
            handle,
            close,
            state,
        })
    }
}

impl<T> Drop for AudioDevice<T> {
    fn drop(&mut self) {
        // SAFETY: The owned handle is closed once before the callback state is dropped.
        unsafe { (self.close)(self.handle.as_ptr()) }
    }
}
