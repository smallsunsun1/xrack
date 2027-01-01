//! C representations and accessors for XRack values.

use super::{Bytes, Handle, Result, arguments, array, ffi, handle, text, write};
use std::{collections::BTreeMap, ptr};
use xrack_runtime::{Color, Date, Length, RecordValue, Time, Value};

macro_rules! scalar {
    ($make:ident, $read:ident, $foreign:ty, $variant:ident, $pack:expr, $unpack:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $make(value: $foreign) -> *mut Handle<Value> {
            ffi(ptr::null_mut(), || {
                Ok(Handle::new(Value::$variant(($pack)(value))))
            })
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $read(value: *const Handle<Value>, out: *mut $foreign) -> i32 {
            ffi(-1, || {
                let Value::$variant(value) = (unsafe { handle(value)? }) else {
                    return Err(concat!("expected XRack ", stringify!($variant)).into());
                };
                unsafe { write(out, ($unpack)(*value)) }
            })
        }
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_scalar_kind(value: *const Handle<Value>) -> i32 {
    ffi(-1, || Ok(scalar_kind(unsafe { handle(value)? })))
}

fn scalar_kind(value: &Value) -> i32 {
    match value_kind(value) {
        tag @ 1..=4 => tag,
        _ => 0,
    }
}

fn value_kind(value: &Value) -> i32 {
    match value {
        // Begin generated host types from bindings/host/types.json
        Value::Bool(_) => 1,
        Value::Int(_) => 2,
        Value::Float(_) => 3,
        Value::String(_) => 4,
        Value::Length(_) => 7,
        Value::Color(_) => 8,
        Value::Date(_) => 9,
        Value::Time(_) => 10,
        Value::Point2D(_) => 11,
        Value::Point3D(_) => 12,
        Value::ColorScheme(_) => 13,
        // End generated host types
        Value::Record(_) => 5,
        Value::StringList(_)
        | Value::StringModel(_)
        | Value::IntList(_)
        | Value::IntModel(_)
        | Value::DateList(_)
        | Value::DateModel(_)
        | Value::RecordList(_) => 6,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_value_kind(value: *const Handle<Value>) -> i32 {
    ffi(-1, || Ok(value_kind(unsafe { handle(value)? })))
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_color_scheme(tag: i32) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        Ok(Handle::new(Value::ColorScheme(xrack_host::color_scheme(
            tag,
        )?)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_read_color_scheme(
    value: *const Handle<Value>,
    out: *mut i32,
) -> i32 {
    ffi(-1, || {
        let Value::ColorScheme(scheme) = (unsafe { handle(value)? }) else {
            return Err("expected XRack ColorScheme".into());
        };
        unsafe { write(out, xrack_host::color_scheme_tag(*scheme)) }
    })
}

scalar!(xrack_bool, xrack_read_bool, u8, Bool, |v| v != 0, u8::from);
scalar!(xrack_int, xrack_read_int, i64, Int, |v| v, |v| v);
scalar!(xrack_float, xrack_read_float, f64, Float, |v| v, |v| v);
scalar!(
    xrack_length,
    xrack_read_length,
    f64,
    Length,
    Length,
    |v: Length| v.0
);
scalar!(
    xrack_color,
    xrack_read_color,
    u32,
    Color,
    Color,
    |v: Color| v.0
);

#[repr(C)]
pub struct Point2Fields {
    x: f64,
    y: f64,
}
#[repr(C)]
pub struct Point3Fields {
    x: f64,
    y: f64,
    z: f64,
}

scalar!(
    xrack_point2d,
    xrack_read_point2d,
    Point2Fields,
    Point2D,
    |v: Point2Fields| xrack_runtime::Point2D::new(Length(v.x), Length(v.y)),
    |v: xrack_runtime::Point2D| Point2Fields { x: v.x.0, y: v.y.0 }
);
scalar!(
    xrack_point3d,
    xrack_read_point3d,
    Point3Fields,
    Point3D,
    |v: Point3Fields| xrack_runtime::Point3D::new(v.x, v.y, v.z),
    |v: xrack_runtime::Point3D| Point3Fields {
        x: v.x,
        y: v.y,
        z: v.z
    }
);

#[repr(C)]
pub struct DateFields {
    year: i64,
    month: i64,
    day: i64,
}

#[repr(C)]
pub struct TimeFields {
    hour: i64,
    minute: i64,
    second: i64,
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_date(fields: DateFields) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let date =
            Date::new(fields.year, fields.month, fields.day).ok_or("invalid Gregorian date")?;
        Ok(Handle::new(Value::Date(date)))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_time(fields: TimeFields) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let time =
            Time::new(fields.hour, fields.minute, fields.second).ok_or("invalid time of day")?;
        Ok(Handle::new(Value::Time(time)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_read_date(value: *const Handle<Value>, out: *mut DateFields) -> i32 {
    ffi(-1, || {
        let Value::Date(date) = (unsafe { handle(value)? }) else {
            return Err("expected XRack Date".into());
        };
        unsafe {
            write(
                out,
                DateFields {
                    year: date.year,
                    month: date.month,
                    day: date.day,
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_read_time(value: *const Handle<Value>, out: *mut TimeFields) -> i32 {
    ffi(-1, || {
        let Value::Time(time) = (unsafe { handle(value)? }) else {
            return Err("expected XRack Time".into());
        };
        unsafe {
            write(
                out,
                TimeFields {
                    hour: time.hour,
                    minute: time.minute,
                    second: time.second,
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_string(value: Bytes) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        Ok(Handle::new(Value::String(
            unsafe { text(value)? }.to_owned(),
        )))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_read_string(value: *const Handle<Value>, out: *mut Bytes) -> i32 {
    ffi(-1, || {
        let Value::String(value) = (unsafe { handle(value)? }) else {
            return Err("expected XRack string".into());
        };
        unsafe {
            write(
                out,
                Bytes {
                    data: value.as_ptr(),
                    size: value.len(),
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record(
    ty: Bytes,
    fields: *const Bytes,
    values: *const *const Handle<Value>,
    count: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let name = unsafe { text(ty)? };
        let fields = unsafe { array(fields, count)? };
        let values = unsafe { arguments(values, count)? };
        let fields = fields
            .iter()
            .zip(values)
            .map(|(field, value)| Ok((unsafe { text(*field)? }.into(), value)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        if fields.len() != count {
            return Err("duplicate XRack record field".into());
        }
        Ok(Handle::new(Value::Record(RecordValue::new(name, fields))))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_field(
    record: *const Handle<Value>,
    name: Bytes,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let Value::Record(record) = (unsafe { handle(record)? }) else {
            return Err("expected XRack record".into());
        };
        let name = unsafe { text(name)? };
        record
            .field(name)
            .cloned()
            .map(Handle::new)
            .ok_or_else(|| format!("unknown record field {name}"))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_list(
    ty: Bytes,
    values: *const *const Handle<Value>,
    count: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let ty = unsafe { text(ty)? };
        let items = unsafe { arguments(values, count)? };
        xrack_host::typed_list(ty, items).map(Handle::new)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_list_length(value: *const Handle<Value>, out: *mut usize) -> i32 {
    ffi(-1, || {
        let length = match unsafe { handle(value)? } {
            Value::IntList(items) => items.len(),
            Value::IntModel(items) => items.len(),
            Value::DateList(items) => items.len(),
            Value::DateModel(items) => items.len(),
            Value::StringList(items) => items.len(),
            Value::StringModel(items) => items.len(),
            Value::RecordList(items) => items.model().len(),
            _ => return Err("expected XRack list".into()),
        };
        unsafe { write(out, length) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_list_at(
    value: *const Handle<Value>,
    index: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let item = match unsafe { handle(value)? } {
            Value::IntList(items) => items.get(index).copied().map(Value::Int),
            Value::IntModel(items) => items.row(index).map(Value::Int),
            Value::DateList(items) => items.get(index).copied().map(Value::Date),
            Value::DateModel(items) => items.row(index).map(Value::Date),
            Value::StringList(items) => items.get(index).cloned().map(Value::String),
            Value::StringModel(items) => items.row(index).map(Value::String),
            Value::RecordList(items) => i64::try_from(index)
                .ok()
                .and_then(|index| items.model().row_at(index))
                .map(Value::Record),
            _ => return Err("expected XRack list".into()),
        };
        item.map(Handle::new)
            .ok_or_else(|| "XRack list index out of bounds".into())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_collection_type(
    value: *const Handle<Value>,
    out: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let name = match unsafe { handle(value)? } {
            Value::Record(record) => record.name(),
            Value::RecordList(records) => records.name(),
            Value::IntList(_) | Value::IntModel(_) => "int",
            Value::DateList(_) | Value::DateModel(_) => "Date",
            Value::StringList(_) | Value::StringModel(_) => "string",
            _ => return Err("expected an XRack record or list".into()),
        };
        unsafe {
            write(
                out,
                Bytes {
                    data: name.as_ptr(),
                    size: name.len(),
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_field_count(
    value: *const Handle<Value>,
    out: *mut usize,
) -> i32 {
    ffi(-1, || {
        let Value::Record(record) = (unsafe { handle(value)? }) else {
            return Err("expected an XRack record".into());
        };
        unsafe { write(out, record.fields().len()) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_entry(
    value: *const Handle<Value>,
    index: usize,
    name: *mut Bytes,
    out: *mut *mut Handle<Value>,
) -> i32 {
    ffi(-1, || {
        if out.is_null() {
            return Err("missing XRack record entry output".into());
        }
        let Value::Record(record) = (unsafe { handle(value)? }) else {
            return Err("expected an XRack record".into());
        };
        let (field, value) = record
            .fields()
            .nth(index)
            .ok_or("XRack record index out of bounds")?;
        unsafe {
            write(
                name,
                Bytes {
                    data: field.as_ptr(),
                    size: field.len(),
                },
            )?;
            write(out, Handle::new(value.clone()))
        }
    })
}
