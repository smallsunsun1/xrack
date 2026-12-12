//! The C ABI behind the generated XRack C++ API. Values never expose Rust layout.
mod application_state_store;
mod browser_authorization;
#[cfg(target_os = "ios")]
mod ios_voice;

use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    rc::Rc,
    slice,
    thread::{self, ThreadId},
};

use xrack_interpreter::{Instance, RecordRowEdit, load_checked_mlir_file};
use xrack_platform_winit::DesktopWindow;
use xrack_runtime::{Color, Date, Length, RecordList, RecordValue, Time, Value};

thread_local! {
    static ERROR: RefCell<CString> = RefCell::new(CString::default());
    static WINDOW: RefCell<Option<DesktopWindow>> = const { RefCell::new(None) };
}

type Result<T> = std::result::Result<T, String>;
type DropFn = extern "C" fn(*mut c_void);
type JobFn = extern "C" fn(*mut c_void);
type Handler =
    extern "C" fn(*mut c_void, *const *const Handle<Value>, usize, *mut *mut Handle<Value>) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    data: *const u8,
    size: usize,
}

pub struct Handle<T> {
    owner: ThreadId,
    value: T,
}

impl<T> Handle<T> {
    fn new(value: T) -> *mut Self {
        Box::into_raw(Box::new(Self {
            owner: thread::current().id(),
            value,
        }))
    }
}

fn error(message: impl AsRef<str>) {
    let message = message.as_ref().replace('\0', "�");
    ERROR.with_borrow_mut(|slot| {
        if let Ok(message) = CString::new(message) {
            *slot = message;
        }
    });
}

fn ffi<T>(fallback: T, action: impl FnOnce() -> Result<T>) -> T {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(Ok(value)) => value,
        Ok(Err(message)) => {
            error(message);
            fallback
        }
        Err(_) => {
            error("XRack host operation panicked");
            fallback
        }
    }
}

unsafe fn array<'a, T>(data: *const T, size: usize) -> Result<&'a [T]> {
    if size == 0 {
        return Ok(&[]);
    }
    if data.is_null() || size > isize::MAX as usize / size_of::<T>().max(1) {
        return Err("invalid XRack input buffer".into());
    }
    Ok(unsafe { slice::from_raw_parts(data, size) })
}

unsafe fn text<'a>(value: Bytes) -> Result<&'a str> {
    std::str::from_utf8(unsafe { array(value.data, value.size)? }).map_err(|e| e.to_string())
}

unsafe fn handle<'a, T>(value: *const Handle<T>) -> Result<&'a T> {
    let value = unsafe { value.as_ref() }.ok_or("null XRack handle")?;
    if value.owner != thread::current().id() {
        return Err("XRack handle accessed from a different thread".into());
    }
    Ok(&value.value)
}

unsafe fn write<T>(out: *mut T, value: T) -> Result<i32> {
    if out.is_null() {
        return Err("null XRack output pointer".into());
    }
    unsafe { out.write(value) };
    Ok(0)
}

unsafe fn arguments(data: *const *const Handle<Value>, count: usize) -> Result<Vec<Value>> {
    unsafe { array(data, count)? }
        .iter()
        .map(|value| unsafe { handle(*value).cloned() })
        .collect()
}

struct Context {
    user: *mut c_void,
    release: DropFn,
}
impl Drop for Context {
    fn drop(&mut self) {
        (self.release)(self.user);
    }
}

struct Posted(Context, JobFn);
// Posted contexts are transferred by the C ABI caller and must be
// destructible on either thread. They run only on the registered UI loop.
unsafe impl Send for Posted {}
impl Posted {
    fn call(self) {
        (self.1)(self.0.user);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_host_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_last_error() -> *const c_char {
    ERROR.with_borrow(|message| message.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_set_error(message: Bytes) {
    if let Ok(message) = unsafe { text(message) } {
        error(message);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_open(
    path: Bytes,
    name: Bytes,
    interface: Bytes,
) -> *mut Handle<Instance> {
    ffi(ptr::null_mut(), || unsafe {
        open_component(text(path)?, text(name)?, text(interface)?, None)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_open_with_state(
    path: Bytes,
    name: Bytes,
    interface: Bytes,
    saved: Bytes,
) -> *mut Handle<Instance> {
    ffi(ptr::null_mut(), || {
        let (path, name, interface, saved) = unsafe {
            (
                text(path)?,
                text(name)?,
                text(interface)?,
                array(saved.data, saved.size)?,
            )
        };
        open_component(path, name, interface, Some(saved))
    })
}

fn open_component(
    path: &str,
    name: &str,
    interface: &str,
    saved: Option<&[u8]>,
) -> Result<*mut Handle<Instance>> {
    let program = load_checked_mlir_file(path, interface).map_err(|error| error.to_string())?;
    if !program.exported_components().any(|export| export == name) {
        return Err(format!("unknown exported XRack component {name}"));
    }
    #[cfg(target_os = "ios")]
    {
        let locale = xrack_runtime::LocaleContext::default();
        locale.set_system_locales(xrack_platform_winit::ios_preferred_locales());
        xrack_mobile_state::open_with_locale(&program, name, saved, locale).map(Handle::new)
    }
    #[cfg(not(target_os = "ios"))]
    xrack_mobile_state::open(&program, name, saved).map(Handle::new)
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_locale(
    component: *const Handle<Instance>,
    locale: Bytes,
) -> i32 {
    ffi(-1, || {
        let context = unsafe { handle(component)? }.locale_context();
        let locale = unsafe { text(locale)? };
        if locale.is_empty() {
            context.follow_system_locale();
        } else {
            context.set_locale(locale)?;
        }
        Ok(0)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_refresh_ios_languages(component: *const Handle<Instance>) {
    ffi((), || {
        unsafe { handle(component)? }
            .locale_context()
            .set_system_locales(xrack_platform_winit::ios_preferred_locales());
        Ok(())
    });
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_application_state(
    component: *const Handle<Instance>,
    state: i32,
    notify: u8,
) {
    use xrack_runtime::{ApplicationState, Component};

    ffi((), || {
        let mut instance = unsafe { handle(component)? }.clone();
        let state = ApplicationState::from_mobile_code(state).ok_or("invalid application state")?;
        instance.publish_application_state(state, notify != 0);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_save_state(
    component: *const Handle<Instance>,
    properties: *const Bytes,
    count: usize,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component)? };
        let properties: Vec<_> = unsafe { array(properties, count)? }
            .iter()
            .map(|property| unsafe { text(*property) })
            .collect::<Result<_>>()?;
        let state = xrack_mobile_state::save(component, &properties)?;
        Ok(Handle::new(Value::String(state)))
    })
}

macro_rules! drop_handle {
    ($function:ident, $type:ty) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $function(value: *mut Handle<$type>) {
            ffi((), || {
                if !value.is_null() {
                    unsafe { handle(value)? };
                    drop(unsafe { Box::from_raw(value) });
                }
                Ok(())
            });
        }
    };
}
drop_handle!(xrack_close, Instance);
drop_handle!(xrack_value_drop, Value);

mod embedded;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_run(component: *const Handle<Instance>) -> i32 {
    ffi(-1, || {
        let instance = unsafe { handle(component)? }.clone();
        let result = xrack_platform_winit::run_desktop(move |desktop| {
            WINDOW.set(Some(desktop.open(instance)?));
            Ok(())
        });
        WINDOW.take();
        result.map(|()| 0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_quit_window() -> i32 {
    ffi(-1, || {
        WINDOW.with_borrow(|window| {
            window
                .as_ref()
                .ok_or("XRack window is not running")?
                .close()
        })?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_get(
    component: *const Handle<Instance>,
    name: Bytes,
) -> *mut Handle<Value> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component)? }.clone();
        component
            .get_snapshot(unsafe { text(name)? })
            .map(Handle::new)
            .map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_set(
    component: *const Handle<Instance>,
    name: Bytes,
    value: *const Handle<Value>,
) -> i32 {
    ffi(-1, || {
        let component = unsafe { handle(component)? }.clone();
        component
            .set(unsafe { text(name)? }, unsafe { handle(value)? }.clone())
            .map_err(|e| e.to_string())?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_invoke(
    component: *const Handle<Instance>,
    name: Bytes,
    values: *const *const Handle<Value>,
    count: usize,
    out: *mut *mut Handle<Value>,
) -> i32 {
    ffi(-1, || {
        unsafe { write(out, ptr::null_mut())? };
        let component = unsafe { handle(component)? }.clone();
        let args = unsafe { arguments(values, count)? };
        let result = component
            .invoke(unsafe { text(name)? }, &args)
            .map_err(|e| e.to_string())?;
        unsafe { write(out, result.map_or(ptr::null_mut(), Handle::new)) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_check_events(component: *const Handle<Instance>) -> i32 {
    ffi(-1, || {
        let component = unsafe { handle(component)? };
        component
            .take_error()
            .map_or(Ok(0), |error| Err(error.to_string()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_on(
    component: *const Handle<Instance>,
    name: Bytes,
    handler: Handler,
    user: *mut c_void,
    release: DropFn,
) -> i32 {
    let context = Rc::new(Context { user, release });
    ffi(-1, || {
        let component = unsafe { handle(component)? }.clone();
        component
            .on(
                unsafe { text(name)? },
                Rc::new(move |args| {
                    let borrowed: Vec<_> = args
                        .iter()
                        .cloned()
                        .map(|value| Handle {
                            owner: thread::current().id(),
                            value,
                        })
                        .collect();
                    let pointers: Vec<_> = borrowed.iter().map(ptr::from_ref).collect();
                    let mut out = ptr::null_mut();
                    let status = handler(context.user, pointers.as_ptr(), pointers.len(), &mut out);
                    let out = if out.is_null() {
                        None
                    } else {
                        Some(unsafe { Box::from_raw(out) }.value)
                    };
                    if status == 0 {
                        Ok(out)
                    } else {
                        Err(ERROR.with_borrow(|message| message.to_string_lossy().into_owned()))
                    }
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn xrack_post(job: JobFn, user: *mut c_void, release: DropFn) -> i32 {
    let posted = Posted(Context { user, release }, job);
    ffi(-1, || {
        match xrack_runtime::invoke_from_event_loop(move || posted.call()) {
            Ok(()) => Ok(0),
            Err(xrack_runtime::EventLoopError::QueueFull) => {
                error(xrack_runtime::EventLoopError::QueueFull.to_string());
                Ok(1)
            }
            Err(error) => Err(error.to_string()),
        }
    })
}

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
    match value {
        Value::Bool(_) => 1,
        Value::Int(_) => 2,
        Value::Float(_) => 3,
        Value::String(_) => 4,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_value_kind(value: *const Handle<Value>) -> i32 {
    ffi(-1, || {
        Ok(match unsafe { handle(value)? } {
            Value::Record(_) => 5,
            Value::StringList(_)
            | Value::StringModel(_)
            | Value::IntList(_)
            | Value::IntModel(_)
            | Value::RecordList(_) => 6,
            Value::Length(_) => 7,
            Value::Color(_) => 8,
            Value::Date(_) => 9,
            Value::Time(_) => 10,
            value => scalar_kind(value),
        })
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
        let value = match ty {
            "int" => Value::IntList(
                items
                    .into_iter()
                    .map(|value| match value {
                        Value::Int(value) => Ok(value),
                        _ => Err("expected int list item".into()),
                    })
                    .collect::<Result<_>>()?,
            ),
            "string" => Value::StringList(
                items
                    .into_iter()
                    .map(|value| match value {
                        Value::String(value) => Ok(value),
                        _ => Err("expected string list item".into()),
                    })
                    .collect::<Result<_>>()?,
            ),
            name => Value::RecordList(RecordList::new(
                name,
                items
                    .into_iter()
                    .map(|value| match value {
                        Value::Record(record) if record.name() == name => Ok(record),
                        _ => Err(format!("expected {name} list item")),
                    })
                    .collect::<Result<_>>()?,
            )),
        };
        Ok(Handle::new(value))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_list_length(value: *const Handle<Value>, out: *mut usize) -> i32 {
    ffi(-1, || {
        let length = match unsafe { handle(value)? } {
            Value::IntList(items) => items.len(),
            Value::IntModel(items) => items.len(),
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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_record_model_length(
    component: *const Handle<Instance>,
    name: Bytes,
    out: *mut usize,
) -> i32 {
    ffi(-1, || {
        let instance = unsafe { handle(component)? }.clone();
        let list = instance
            .record_model(unsafe { text(name)? })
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
        let instance = unsafe { handle(component)? }.clone();
        let list = instance
            .record_model(unsafe { text(name)? })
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
        let instance = unsafe { handle(component)? }.clone();
        let [model, row, scope] = instance
            .record_model_row_key(unsafe { text(name)? }, index)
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
        let instance = unsafe { handle(component)? }.clone();
        let key = xrack_runtime::RowKey::from_parts([key.model, key.row, key.scope]);
        match instance
            .record_model_row_index(unsafe { text(name)? }, key)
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
        let instance = unsafe { handle(component)? }.clone();
        instance
            .edit_record_rows(unsafe { text(name)? }, edit)
            .map_err(|error| error.to_string())?;
        Ok(0)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_copy_opened_documents(
    urls: *const *const c_void,
    count: usize,
    max_total_bytes: u64,
) -> *mut xrack_platform_winit::OpenedDocuments {
    ffi(ptr::null_mut(), || {
        let urls = unsafe { array(urls, count)? };
        let batch =
            unsafe { xrack_platform_winit::copy_ios_opened_documents(urls, max_total_bytes)? };
        Ok(Box::into_raw(Box::new(batch)))
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_count(
    batch: *const xrack_platform_winit::OpenedDocuments,
) -> usize {
    unsafe { batch.as_ref() }.map_or(0, |batch| batch.paths().len())
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_path(
    batch: *const xrack_platform_winit::OpenedDocuments,
    index: usize,
    out: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let batch = unsafe { batch.as_ref() }.ok_or("Expected a document batch.")?;
        let path = batch
            .paths()
            .get(index)
            .and_then(|path| path.to_str())
            .ok_or("The document path is missing or not UTF-8.")?;
        let output = unsafe { out.as_mut() }.ok_or("Expected a document path output.")?;
        *output = Bytes {
            data: path.as_ptr(),
            size: path.len(),
        };
        Ok(0)
    })
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_drop(batch: *mut xrack_platform_winit::OpenedDocuments) {
    ffi((), || {
        if !batch.is_null() {
            drop(unsafe { Box::from_raw(batch) });
        }
        Ok(())
    });
}
