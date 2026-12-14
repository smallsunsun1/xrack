//! Access live record models through their owning component.

use super::{Bytes, Handle, ffi, handle, text, write};
use std::ptr;
use xrack_interpreter::{Instance, RecordRowEdit};
use xrack_runtime::Value;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_length(
    component: *const Handle<Instance>,
    name: Bytes,
    out: *mut usize,
) -> i32 {
    ffi(-1, || {
        let (instance, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        let list = instance
            .record_model(name)
            .map_err(|error| error.to_string())?;
        unsafe { write(out, list.model().len()) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_row(
    component: *const Handle<Instance>,
    name: Bytes,
    index: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let (instance, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        let list = instance
            .record_model(name)
            .map_err(|error| error.to_string())?;
        let row = list
            .model()
            .row(index)
            .ok_or("XRack model index out of bounds")?;
        Ok(Handle::new(Value::Record(row)))
    })
}

#[repr(C)]
pub struct ModelRowKey {
    model: u64,
    row: u64,
    scope: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_key(
    component: *const Handle<Instance>,
    name: Bytes,
    index: usize,
    out: *mut ModelRowKey,
) -> i32 {
    ffi(-1, || {
        let (instance, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        let [model, row, scope] = instance
            .record_model_row_key(name, index)
            .map_err(|error| error.to_string())?
            .into_parts();
        unsafe { write(out, ModelRowKey { model, row, scope }) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_index_of_key(
    component: *const Handle<Instance>,
    name: Bytes,
    key: ModelRowKey,
    out: *mut usize,
) -> i32 {
    ffi(-1, || {
        let (instance, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        let key = xrack_runtime::RowKey::from_parts([key.model, key.row, key.scope]);
        match instance
            .record_model_row_index(name, key)
            .map_err(|error| error.to_string())?
        {
            Some(index) => {
                unsafe { write(out, index)? };
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_edit(
    component: *const Handle<Instance>,
    name: Bytes,
    action: u32,
    index: usize,
    destination: usize,
    row: *const Handle<Value>,
) -> i32 {
    ffi(-1, || {
        let edit = match action {
            0 | 1 => {
                let Value::Record(row) = (unsafe { handle(row)? }) else {
                    return Err("expected an XRack model row".into());
                };
                if action == 0 {
                    RecordRowEdit::Insert(index, row.clone())
                } else {
                    RecordRowEdit::Replace(index, row.clone())
                }
            }
            2 => RecordRowEdit::Remove(index),
            3 => RecordRowEdit::Move {
                from: index,
                to: destination,
            },
            _ => return Err("unknown XRack model edit".into()),
        };
        let (instance, name) =
            xrack_host::member(unsafe { handle(component)? }, unsafe { text(name)? })?;
        instance
            .edit_record_rows(name, edit)
            .map_err(|error| error.to_string())?;
        Ok(0)
    })
}
