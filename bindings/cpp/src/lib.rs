//! The C ABI behind the generated XRack C++ API. Values never expose Rust layout.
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

use xrack_interpreter::{Instance, load_checked_mlir_file};
use xrack_platform_winit::DesktopWindow;
use xrack_runtime::{Color, Length, RecordList, RecordValue, Value};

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
    ffi(ptr::null_mut(), || {
        let (path, name, interface) = unsafe { (text(path)?, text(name)?, text(interface)?) };
        let program = load_checked_mlir_file(path, interface).map_err(|e| e.to_string())?;
        if !program.exported_components().any(|export| export == name) {
            return Err(format!("unknown exported XRack component {name}"));
        }
        Ok(Handle::new(
            program.create(name).map_err(|e| e.to_string())?,
        ))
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
            Value::StringList(items) => items.len(),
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
            Value::StringList(items) => items.get(index).cloned().map(Value::String),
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
