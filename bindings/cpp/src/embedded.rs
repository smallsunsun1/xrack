use super::{Bytes, Handle, ffi, handle, text, write};
use std::{cell::RefCell, ptr};
use xrack_interpreter::Instance;
use xrack_platform_winit::{EmbeddedPointer, EmbeddedView, offscreen_view};
use xrack_runtime::{KeyEvent, KeyModifiers, Length, WheelEvent};

type View = RefCell<EmbeddedView>;

pub struct Bitmap {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

drop_handle!(xrack_view_drop, View);
drop_handle!(xrack_bitmap_drop, Bitmap);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_new(
    component: *const Handle<Instance>,
    width: u32,
    height: u32,
    scale: f32,
) -> *mut Handle<View> {
    ffi(ptr::null_mut(), || {
        let component = unsafe { handle(component) }?.clone();
        Ok(Handle::new(RefCell::new(offscreen_view(
            component,
            [width, height],
            scale,
        )?)))
    })
}

fn with_view<T>(
    view: *const Handle<View>,
    action: impl FnOnce(&mut EmbeddedView) -> super::Result<T>,
) -> super::Result<T> {
    let view = unsafe { handle(view) }?;
    let mut view = view
        .try_borrow_mut()
        .map_err(|_| "XRack view is already handling an event")?;
    action(&mut view)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_resize(
    view: *const Handle<View>,
    width: u32,
    height: u32,
    scale: f32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| view.resize([width, height], scale).map(|()| 0))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_render(view: *const Handle<View>) -> *mut Handle<Bitmap> {
    ffi(ptr::null_mut(), || {
        with_view(view, |view| {
            let snapshot = view.snapshot()?;
            Ok(Handle::new(Bitmap {
                width: snapshot.width,
                height: snapshot.height,
                rgba: snapshot.rgba,
            }))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_bitmap_read(
    bitmap: *const Handle<Bitmap>,
    width: *mut u32,
    height: *mut u32,
    bytes: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let bitmap = unsafe { handle(bitmap) }?;
        if width.is_null() || height.is_null() || bytes.is_null() {
            return Err("null XRack bitmap output pointer".into());
        }
        unsafe {
            write(width, bitmap.width)?;
            write(height, bitmap.height)?;
            write(
                bytes,
                Bytes {
                    data: bitmap.rgba.as_ptr(),
                    size: bitmap.rgba.len(),
                },
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_pointer(
    view: *const Handle<View>,
    phase: u32,
    x: f32,
    y: f32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if !x.is_finite() || !y.is_finite() {
                return Err("invalid XRack pointer position".into());
            }
            let point = xrack_platform_winit::EmbeddedPoint { x, y };
            let event = match phase {
                0 => EmbeddedPointer::Move(point),
                1 => EmbeddedPointer::Down(point),
                2 => EmbeddedPointer::Up(point),
                3 => EmbeddedPointer::Cancel,
                4 => EmbeddedPointer::Leave,
                _ => return Err("unknown XRack pointer phase".into()),
            };
            Ok(i32::from(view.pointer(event)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_wheel(
    view: *const Handle<View>,
    x: f32,
    y: f32,
    delta_x: f64,
    delta_y: f64,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            if !x.is_finite() || !y.is_finite() || !delta_x.is_finite() || !delta_y.is_finite() {
                return Err("invalid XRack wheel coordinates".into());
            }
            view.wheel(
                xrack_platform_winit::EmbeddedPoint { x, y },
                WheelEvent {
                    delta_x: Length(delta_x),
                    delta_y: Length(delta_y),
                    ..Default::default()
                },
            );
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_key(
    view: *const Handle<View>,
    key: Bytes,
    inserted: Bytes,
    modifiers: u32,
    pressed: u8,
    repeat: u8,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let event = KeyEvent {
                key: unsafe { text(key) }?.to_owned(),
                text: unsafe { text(inserted) }?.to_owned(),
                modifiers: KeyModifiers {
                    shift: modifiers & 1 != 0,
                    control: modifiers & 2 != 0,
                    alt: modifiers & 4 != 0,
                    meta: modifiers & 8 != 0,
                    primary: modifiers & if cfg!(target_os = "macos") { 8 } else { 2 } != 0,
                },
                repeat: repeat != 0,
            };
            Ok(i32::from(view.keyboard(&event, pressed != 0)))
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_focus(view: *const Handle<View>, focused: u8) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            view.set_focused(focused != 0);
            Ok(0)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_ime_area(
    view: *const Handle<View>,
    x: *mut f32,
    y: *mut f32,
    width: *mut f32,
    height: *mut f32,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let Some(rect) = view.ime_area() else {
                return Ok(0);
            };
            if x.is_null() || y.is_null() || width.is_null() || height.is_null() {
                return Err("null XRack IME rectangle output pointer".into());
            }
            unsafe {
                write(x, rect.x)?;
                write(y, rect.y)?;
                write(width, rect.width)?;
                write(height, rect.height)?;
            }
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_next_frame(
    view: *const Handle<View>,
    seconds: *mut f64,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let Some(delay) = view.next_frame_delay() else {
                return Ok(0);
            };
            unsafe { write(seconds, delay.as_secs_f64())? };
            Ok(1)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_view_composition(
    view: *const Handle<View>,
    phase: u32,
    id: u64,
    value: Bytes,
) -> i32 {
    ffi(-1, || {
        with_view(view, |view| {
            let handled = match phase {
                0 => view.begin_composition(id),
                1 => view.update_composition(id, unsafe { text(value) }?.to_owned()),
                2 => view.commit_composition(id, unsafe { text(value) }?),
                3 => view.cancel_composition(id),
                _ => return Err("unknown XRack composition phase".into()),
            };
            Ok(i32::from(handled))
        })
    })
}
