use crate::MediaError;
#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
use crate::ff::XrackAudioDevice;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};
#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
use xrack_audio_sys::XrackAudioDevice;

pub(crate) const PLAYBACK_CHANNELS: usize = 2;
pub(crate) const PLAYBACK_RATE: u32 = 48_000;

pub(crate) fn interruption_generation() -> u32 {
    #[cfg(target_os = "ios")]
    // SAFETY: The native implementation reads a process-lifetime atomic counter.
    return unsafe { xrack_audio_sys::xr_audio_interruption_generation() };
    #[cfg(all(target_os = "android", feature = "ffmpeg"))]
    return crate::native::android_focus::interruption_generation();
    #[cfg(not(any(target_os = "ios", all(target_os = "android", feature = "ffmpeg"))))]
    0
}

pub(crate) struct AudioDevice<T> {
    handle: NonNull<XrackAudioDevice>,
    close: unsafe extern "C" fn(*mut XrackAudioDevice),
    #[cfg(target_os = "ios")]
    pub(crate) generation: u32,
    pub(crate) state: Arc<T>,
}

impl<T: Send + Sync> AudioDevice<T> {
    pub(crate) fn open(
        state: Arc<T>,
        render: unsafe extern "C" fn(*mut c_void, *mut f32, u32, u32),
    ) -> Result<Self, MediaError> {
        Self::open_output(state, render, false)
    }

    pub(crate) fn open_effect(
        state: Arc<T>,
        render: unsafe extern "C" fn(*mut c_void, *mut f32, u32, u32),
    ) -> Result<Self, MediaError> {
        Self::open_output(state, render, true)
    }

    fn open_output(
        state: Arc<T>,
        render: unsafe extern "C" fn(*mut c_void, *mut f32, u32, u32),
        _effect: bool,
    ) -> Result<Self, MediaError> {
        #[cfg(target_os = "ios")]
        let generation = interruption_generation();
        #[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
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
        #[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
        let (open, close) = (
            if _effect {
                xrack_audio_sys::xr_sound_audio_open
            } else {
                xrack_audio_sys::xr_audio_open
            },
            xrack_audio_sys::xr_audio_close,
        );

        // The callback state stays alive until close has joined the device.
        let handle = unsafe { open(Some(render), Arc::as_ptr(&state).cast_mut().cast()) };
        let handle = NonNull::new(handle)
            .ok_or_else(|| MediaError("no audio output device is available".into()))?;
        Ok(Self {
            handle,
            close,
            #[cfg(target_os = "ios")]
            generation,
            state,
        })
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn resume(&mut self, generation: u32) -> Result<(), MediaError> {
        // SAFETY: The audio worker owns this live device and serializes start and close.
        let result = unsafe { xrack_audio_sys::xr_audio_resume(self.handle.as_ptr()) };
        if result != 0 {
            return Err(MediaError("Could not resume the iOS audio output".into()));
        }
        self.generation = generation;
        Ok(())
    }
}

impl<T> Drop for AudioDevice<T> {
    fn drop(&mut self) {
        // SAFETY: The owned handle is closed once before the callback state is dropped.
        unsafe { (self.close)(self.handle.as_ptr()) }
    }
}
