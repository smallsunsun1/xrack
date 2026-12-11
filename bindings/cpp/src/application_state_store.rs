use super::{Bytes, Handle, array, ffi, handle, text, write};
use std::ptr;
use xrack_platform_winit::ApplicationStateStore;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_store_load(
    directory: Bytes,
    key: Bytes,
    out: *mut *mut Handle<Vec<u8>>,
) -> i32 {
    ffi(-1, || {
        if out.is_null() {
            return Err("missing XRack state store output".into());
        }
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        let state = store
            .load(unsafe { text(key)? })
            .map_err(|error| error.to_string())?;
        let found = state.is_some();
        unsafe { write(out, state.map_or(ptr::null_mut(), Handle::new))? };
        Ok(i32::from(found))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_store_save(directory: Bytes, key: Bytes, state: Bytes) -> i32 {
    ffi(-1, || {
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        store
            .save(unsafe { text(key)? }, unsafe {
                array(state.data, state.size)?
            })
            .map_err(|error| error.to_string())?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_store_remove(directory: Bytes, key: Bytes) -> i32 {
    ffi(-1, || {
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        store
            .remove(unsafe { text(key)? })
            .map(i32::from)
            .map_err(|error| error.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_data_bytes(
    state: *const Handle<Vec<u8>>,
    out: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let state = unsafe { handle(state)? };
        unsafe {
            write(
                out,
                Bytes {
                    data: state.as_ptr(),
                    size: state.len(),
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_data_drop(state: *mut Handle<Vec<u8>>) {
    ffi((), || {
        if !state.is_null() {
            unsafe { drop(Box::from_raw(state)) };
        }
        Ok(())
    });
}
