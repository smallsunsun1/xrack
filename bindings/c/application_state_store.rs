use super::{Bytes, Handle, array, ffi, handle, text, write};
use std::{ffi::c_void, ptr, sync::Arc, time::Duration};
use xrack_platform_winit::{
    ApplicationStateStore, ApplicationStateWriter, StateWriteConflict, StateWriteOutcome,
};

type Writer = Handle<Arc<ApplicationStateWriter>>;
type Completion = extern "C" fn(*mut c_void, i32, Bytes);

// A NULL descriptor means absent. The caller owns any nonempty buffer for
// the duration of the call, including when the buffer contains binary data.
unsafe fn borrow_snapshot<'a>(value: *const Bytes) -> super::Result<Option<&'a [u8]>> {
    unsafe {
        value
            .as_ref()
            .map(|bytes| array(bytes.data, bytes.size))
            .transpose()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_writer_new(
    directory: Bytes,
    key: Bytes,
    interval_ms: u64,
) -> *mut Writer {
    ffi(ptr::null_mut(), || {
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        let writer = store
            .writer(unsafe { text(key)? }, Duration::from_millis(interval_ms))
            .map_err(|e| e.to_string())?;
        Ok(Handle::new(Arc::new(writer)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_writer_new_guarded(
    directory: Bytes,
    key: Bytes,
    expected: *const Bytes,
    interval_ms: u64,
) -> *mut Writer {
    ffi(ptr::null_mut(), || {
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        let base = unsafe { borrow_snapshot(expected)? }.map(ToOwned::to_owned);
        let writer = store
            .guarded_writer(
                unsafe { text(key)? },
                base,
                Duration::from_millis(interval_ms),
            )
            .map_err(|e| e.to_string())?;
        Ok(Handle::new(Arc::new(writer)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_writer_stage(
    writer: *const Writer,
    snapshot: *const Bytes,
    completion: Option<Completion>,
    context: *mut c_void,
) -> i32 {
    ffi(-1, || {
        // A superseded callback may release the caller's handle inline.
        let writer = unsafe { handle(writer)? }.clone();
        let completion = completion.ok_or("missing XRack write callback")?;
        let bytes = unsafe { borrow_snapshot(snapshot)? }.map(ToOwned::to_owned);
        // The client retains its opaque token across threads until completion.
        let context = context.expose_provenance();
        writer.stage_with_completion(bytes, move |result| {
            let (outcome, message) = match result {
                Ok(StateWriteOutcome::Applied) => (1, String::new()),
                Ok(StateWriteOutcome::Superseded) => (0, String::new()),
                Err(error) if StateWriteConflict::is(&error) => (-2, error.to_string()),
                Err(error) => (-1, error.to_string()),
            };
            completion(
                ptr::with_exposed_provenance_mut(context),
                outcome,
                Bytes {
                    data: message.as_ptr(),
                    size: message.len(),
                },
            );
        });
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_writer_request_flush(writer: *const Writer) -> i32 {
    ffi(-1, || {
        unsafe { handle(writer)? }.request_flush();
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_state_writer_drop(writer: *mut Writer) {
    ffi((), || {
        if !writer.is_null() {
            unsafe { drop(Box::from_raw(writer)) };
        }
        Ok(())
    });
}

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
pub unsafe extern "C" fn xrack_state_store_compare_exchange(
    directory: Bytes,
    key: Bytes,
    expected: *const Bytes,
    replacement: *const Bytes,
) -> i32 {
    ffi(-1, || {
        let store = ApplicationStateStore::new(unsafe { text(directory)? });
        let expected = unsafe { borrow_snapshot(expected)? };
        let replacement = unsafe { borrow_snapshot(replacement)? };
        store
            .compare_exchange(unsafe { text(key)? }, expected, replacement)
            .map(i32::from)
            .map_err(|error| error.to_string())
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
