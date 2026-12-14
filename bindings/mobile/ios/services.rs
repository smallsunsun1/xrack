//! Services shared with the Android SDK. Only the C value conversions live here.
use crate::c::{Bytes, Handle, array, ffi, text};
use std::ptr;
use xrack_host::mobile::{self, FrameSamples};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_valid_delivery(id: Bytes, route: Bytes) -> i32 {
    ffi(0, || {
        Ok(i32::from(mobile::valid_delivery(
            unsafe { text(id)? },
            unsafe { text(route)? },
        )))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_delivery(
    previous: *const Bytes,
    id: Bytes,
    route: Bytes,
    out: *mut *mut Handle<Vec<u8>>,
) -> i32 {
    ffi(-1, || {
        let out = unsafe { out.as_mut() }.ok_or("Missing inbox result")?;
        *out = ptr::null_mut();
        let previous = unsafe { previous.as_ref() }
            .map(|b| unsafe { array(b.data, b.size) })
            .transpose()?;
        let id = (!id.data.is_null())
            .then(|| unsafe { text(id) })
            .transpose()?;
        let route = (!route.data.is_null())
            .then(|| unsafe { text(route) })
            .transpose()?;
        if let Some(data) = mobile::delivery_update(previous, id, route)? {
            *out = Handle::new(data);
            return Ok(1);
        }
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_profile_csv(
    data: *const u64,
    words: usize,
    written: u64,
) -> *mut Handle<Vec<u8>> {
    ffi(ptr::null_mut(), || {
        let frames = FrameSamples::new(unsafe { array(data, words)? }, written)?;
        Ok(Handle::new(frames.csv().into_bytes()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_profile_summary(
    data: *const u64,
    words: usize,
    written: u64,
    budget: f64,
    out: *mut f64,
    len: usize,
) -> i32 {
    ffi(-1, || {
        let summary =
            FrameSamples::new(unsafe { array(data, words)? }, written)?.summary(budget)?;
        if out.is_null() || len < summary.len() {
            return Err("Invalid summary buffer".into());
        }
        // SAFETY: the C caller supplies a separate buffer for six doubles.
        unsafe { ptr::copy_nonoverlapping(summary.as_ptr(), out, summary.len()) };
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_voice_schedule(
    state: *mut u64,
    words: usize,
    prefill: usize,
    incoming: u64,
) -> i32 {
    ffi(-1, || {
        if state.is_null()
            || words > xrack_mobile_voice::JITTER_HEADER + xrack_mobile_voice::MAX_JITTER_CAPACITY
        {
            return Err("Invalid jitter storage".into());
        }
        // SAFETY: Swift grants exclusive access to this array for this call.
        let state = unsafe { std::slice::from_raw_parts_mut(state, words) };
        Ok(xrack_mobile_voice::schedule(
            state,
            prefill,
            (incoming != u64::MAX).then_some(incoming),
            u64::MAX,
        ))
    })
}
