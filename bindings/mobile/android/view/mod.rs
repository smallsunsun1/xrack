mod dialog;
mod file_drop;
mod models;
mod values;
mod web_view;

use crate::jni_result;
use jni::{
    Env, EnvUnowned, jni_sig, jni_str,
    objects::{JByteArray, JFloatArray, JLongArray, JObject, JObjectArray, JString, JValue},
    sys::{JNIEnv, jboolean, jobject},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
    time::{Duration, Instant},
};
use values::{from_java, from_java_array, to_java, to_java_array};
use xrack_interpreter::{Instance, load_mlir_file};
use xrack_platform_winit::{
    EmbeddedAppearance, EmbeddedEditorAction, EmbeddedFontScale, EmbeddedPoint, EmbeddedPointer,
    EmbeddedPresent, EmbeddedRect, EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTextMenu,
    EmbeddedTouchPhase, MobileEmbeddedView, MobileSurfaceTarget, android_embedded_action_request,
    android_sampled_font_scale, measure_embedded_component,
};
use xrack_runtime::{
    ApplicationState, ColorScheme, Component, ComponentExt, KeyEvent, KeyModifiers,
    LayoutDirection, LocaleContext, Value,
};

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut JNIEnv, surface: jobject) -> *mut c_void;
}

#[derive(Default)]
struct Registry {
    next_id: i64,
    views: BTreeMap<i64, Rc<AndroidView>>,
}

struct AndroidView {
    component: Instance,
    view: RefCell<Option<MobileEmbeddedView>>,
    submitted_frames: Cell<i64>,
    connections: RefCell<BTreeMap<i64, xrack_runtime::Connection>>,
    observations: RefCell<BTreeMap<i64, Rc<xrack_host::PropertyObservation>>>,
}

thread_local! {
    static VIEWS: RefCell<Registry> = RefCell::new(Registry::default());
}

type Result<T> = std::result::Result<T, String>;

fn state(token: i64) -> Result<Rc<AndroidView>> {
    VIEWS.with_borrow(|registry| {
        registry
            .views
            .get(&token)
            .cloned()
            .ok_or_else(|| "XRack surface view is closed".into())
    })
}

fn with_view<T>(
    token: i64,
    run: impl FnOnce(&Instance, &mut Option<MobileEmbeddedView>) -> Result<T>,
) -> Result<T> {
    let state = state(token)?;
    let mut view = state
        .view
        .try_borrow_mut()
        .map_err(|error| error.to_string())?;
    run(&state.component, &mut view)
}

fn extent(width: i32, height: i32) -> Result<[u32; 2]> {
    Ok([
        u32::try_from(width).map_err(|error| error.to_string())?,
        u32::try_from(height).map_err(|error| error.to_string())?,
    ])
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeOpen<'local>(
    env: EnvUnowned<'local>,
    view: JObject<'local>,
    path: JString<'local>,
    component: JString<'local>,
    saved: JByteArray<'local>,
    preferred_locales: JString<'local>,
) -> i64 {
    Java_dev_xrack_platform_XRackSurfaceView_nativeOpenChecked(
        env,
        view,
        path,
        component,
        saved,
        preferred_locales,
        JString::null(),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeOpenChecked<'local>(
    mut env: EnvUnowned<'local>,
    view: JObject<'local>,
    path: JString<'local>,
    component: JString<'local>,
    saved: JByteArray<'local>,
    preferred_locales: JString<'local>,
    expected_interface: JString<'local>,
) -> i64 {
    env.with_env(|env| {
        let context = env
            .call_method(
                &view,
                jni_str!("getContext"),
                jni_sig!("()Landroid/content/Context;"),
                &[],
            )?
            .l()?;
        xrack_platform_winit::register_android_media_host(env, &context)?;
        let path = path.try_to_string(env)?;
        let component = component.try_to_string(env)?;
        let saved = (!saved.is_null())
            .then(|| env.convert_byte_array(&saved))
            .transpose()?;
        let tags = preferred_locales.try_to_string(env)?;
        let expected = (!expected_interface.is_null())
            .then(|| expected_interface.try_to_string(env))
            .transpose()?;
        let open = || {
            let program = if let Some(expected) = expected {
                xrack_interpreter::load_checked_mlir_file(path, &expected)
            } else {
                load_mlir_file(path)
            }
            .map_err(|error| error.to_string())?;
            let locale = LocaleContext::default();
            locale.set_system_locales(tags.split(','));
            let instance = xrack_host::state::open_with_locale(
                &program,
                &component,
                saved.as_deref(),
                locale,
            )?;
            VIEWS.with_borrow_mut(|registry| {
                let id = registry
                    .next_id
                    .checked_add(1)
                    .ok_or("XRack view IDs exhausted")?;
                registry.next_id = id;
                registry.views.insert(
                    id,
                    Rc::new(AndroidView {
                        component: instance,
                        view: RefCell::new(None),
                        submitted_frames: Cell::new(0),
                        connections: RefCell::default(),
                        observations: RefCell::default(),
                    }),
                );
                Ok(id)
            })
        };
        jni_result(env, open())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSetLocale<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    locale: JString<'local>,
) {
    env.with_env(|env| {
        let name = (!locale.is_null())
            .then(|| locale.try_to_string(env))
            .transpose()?;
        jni_result(
            env,
            state(token).and_then(|view| {
                let context = view.component.locale_context();
                if let Some(name) = name {
                    context.set_locale(&name)?;
                } else {
                    context.follow_system_locale();
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSystemLocales<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    tags: JString<'local>,
) {
    env.with_env(|env| {
        let tags = tags.try_to_string(env)?;
        jni_result(
            env,
            state(token).map(|view| {
                view.component
                    .locale_context()
                    .set_system_locales(tags.split(','));
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeAttach<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    surface: JObject<'local>,
    width: i32,
    height: i32,
    scale: f32,
) {
    env.with_env(|env| {
        let result = with_view(token, |component, view| {
            let pixels = extent(width, height)?;
            // SAFETY: JNI owns the local Surface reference through this call.
            let window = unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) };
            let window = NonNull::new(window).ok_or("Android returned no native window")?;
            // SAFETY: ANativeWindow_fromSurface returned one owned reference.
            let target = unsafe { MobileSurfaceTarget::from_native(window) };
            if let Some(view) = view {
                view.resize(pixels, scale)?;
                view.attach(target)?;
                view.input().set_focused(true);
            } else {
                let vm = env.get_java_vm().map_err(|error| error.to_string())?;
                *view = Some(MobileEmbeddedView::new(
                    component.clone(),
                    target,
                    pixels,
                    scale,
                    vm,
                )?);
            }
            Ok(())
        });
        jni_result(env, result)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeResize(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    width: i32,
    height: i32,
    scale: f32,
) {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    view.resize(extent(width, height)?, scale)?;
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativePauseFrameAnimations(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.input().pause_frame_animations();
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTrimRenderCaches(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.input().trim_render_caches();
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeDetach(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.detach();
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeMeasureContent<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    width: f32,
    height: f32,
    exact: i32,
    text_scale: f32,
    font_sizes: JFloatArray<'local>,
    bold: jboolean,
    output: JFloatArray<'local>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let measured = (|| {
            let state = state(token)?;
            let scale = android_sampled_font_scale(env, &font_sizes)
                .or_else(|| EmbeddedFontScale::linear(text_scale))
                .unwrap_or_default();
            measure_embedded_component(
                &state.component,
                [width, height].map(|value| (value >= 0.0).then_some(value)),
                [exact & 1 != 0, exact & 2 != 0],
                scale,
                bold,
            )
        })();
        if let Ok(size) = measured {
            output.set_region(env, 0, &size)?;
            return Ok(true);
        }
        Ok(false)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeGeometry<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    keyboard_x: f32,
    keyboard_y: f32,
    keyboard_width: f32,
    keyboard_height: f32,
) {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                let Some(view) = view else {
                    return Ok(());
                };
                let keyboard = (keyboard_width != 0.0 && keyboard_height != 0.0).then(|| {
                    EmbeddedRect::new(keyboard_x, keyboard_y, keyboard_width, keyboard_height)
                });
                view.input()
                    .set_content_geometry([left, top, right, bottom], keyboard)
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeAppearance<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    text_scale: f32,
    font_sizes: JFloatArray<'local>,
    dark: bool,
    right_to_left: bool,
    increased_contrast: bool,
    bold_text: bool,
    reduce_motion: bool,
) {
    env.with_env(|env| {
        let font_scale = android_sampled_font_scale(env, &font_sizes);
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    let appearance = EmbeddedAppearance {
                        color_scheme: if dark {
                            ColorScheme::Dark
                        } else {
                            ColorScheme::Light
                        },
                        layout_direction: if right_to_left {
                            LayoutDirection::RightToLeft
                        } else {
                            LayoutDirection::LeftToRight
                        },
                        text_scale,
                        increased_contrast,
                        bold_text,
                        reduce_motion,
                        ..EmbeddedAppearance::default()
                    };
                    if let Some(scale) = font_scale {
                        view.input()
                            .set_appearance_with_font_scale(appearance, scale);
                    } else {
                        view.input().set_appearance(appearance)?;
                    }
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeClose(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _closed = VIEWS.with_borrow_mut(|registry| registry.views.remove(&token));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSubmittedFrameCount(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) -> i64 {
    state(token).map_or(0, |view| view.submitted_frames.get())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativePresent(
    env: EnvUnowned<'_>,
    activity: JObject<'_>,
    token: i64,
    force: jboolean,
) -> i64 {
    Java_dev_xrack_platform_XRackSurfaceView_nativePresentAtAnimationRate(
        env, activity, token, force, 0,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativePresentAtAnimationRate(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    force: jboolean,
    frames_per_second: i32,
) -> i64 {
    env.with_env(|env| jni_result(env, present_at_rate(token, force, frames_per_second)))
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeProfileDisplayFrame<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    force: jboolean,
    frames_per_second: i32,
    stages: JLongArray<'local>,
) -> i64 {
    env.with_env(|env| {
        let (delay, elapsed) = xrack_platform_winit::measure_embedded_frame(|| {
            present_at_rate(token, force, frames_per_second)
        });
        stages.set_region(env, 0, &elapsed.map(|v| v as i64))?;
        jni_result(env, delay)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

fn present_at_rate(token: i64, force: jboolean, frames_per_second: i32) -> Result<i64> {
    with_view(token, |component, view| {
        let rate = u16::try_from(frames_per_second).map_err(|error| error.to_string())?;
        let Some(view) = view else {
            return Ok(-1);
        };
        let status = view.present_display_frame(force)?;
        if status.is_some()
            && let Ok(host) = state(token)
        {
            let submitted = view.input().submitted_frame_count();
            host.submitted_frames
                .set(submitted.min(i64::MAX as u64) as i64);
        }
        if let Some(error) = component.take_error() {
            return Err(error.to_string());
        }
        match status {
            Some(EmbeddedPresent::Retry | EmbeddedPresent::Lost) => return Ok(0),
            Some(EmbeddedPresent::Occluded) => return Ok(-1),
            Some(EmbeddedPresent::Presented) | None => {}
        }
        Ok(view
            .input()
            .next_display_frame_delay_at_rate(rate)
            .map_or(-1, |delay| {
                delay.as_nanos().div_ceil(1_000_000).min(i64::MAX as u128) as i64
            }))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeContact<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'_>,
    token: i64,
    phase: i32,
    id: i32,
    x: f32,
    y: f32,
    touch: bool,
    scroll_output: JFloatArray<'local>,
    age_millis: i64,
) -> i32 {
    if id < 0 || !x.is_finite() || !y.is_finite() {
        return 0;
    }
    let point = EmbeddedPoint { x, y };
    let sends_scroll = !scroll_output.is_null();
    let now = Instant::now();
    let sampled_at = now
        .checked_sub(Duration::from_millis(age_millis.max(0) as u64))
        .unwrap_or(now);
    let (request, motion) = with_view(token, |_, view| {
        let Some(view) = view else {
            return Ok((0, [0.0; 4]));
        };
        if touch {
            let phase = match phase {
                0 => EmbeddedTouchPhase::Begin,
                1 => EmbeddedTouchPhase::Move,
                2 => EmbeddedTouchPhase::End,
                3 => EmbeddedTouchPhase::Cancel,
                _ => return Ok((0, [0.0; 4])),
            };
            let input = view.input();
            let mut motion = [0.0; 4];
            if sends_scroll && phase == EmbeddedTouchPhase::End {
                motion[..2].copy_from_slice(&input.host_scroll_fling_at(id as u64, sampled_at));
            }
            input.touch_at(id as u64, phase, point, sampled_at);
            if sends_scroll && phase == EmbeddedTouchPhase::Move {
                motion = input.take_host_scroll(id as u64);
            }
            let request = input
                .take_touch_keyboard_request()
                .map_or(0, |request| request as i32);
            return Ok((request, motion));
        } else {
            let event = match phase {
                0 => EmbeddedPointer::Down(point),
                1 => EmbeddedPointer::Move(point),
                2 => EmbeddedPointer::Up(point),
                3 => EmbeddedPointer::Cancel,
                _ => return Ok((0, [0.0; 4])),
            };
            view.input().pointer(event);
        }
        Ok((0, [0.0; 4]))
    })
    .unwrap_or_default();
    if sends_scroll {
        env.with_env(|env| scroll_output.set_region(env, 0, &motion))
            .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
    }
    request
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTouchScrollPolicy(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    id: i32,
) -> i32 {
    // -1 allows ordinary interception, 0 keeps the touch, and positive values
    // use Android's nested scroll axis flags.
    if id < 0 {
        return 0;
    }
    with_view(token, |_, view| {
        Ok(view
            .as_mut()
            .and_then(|view| view.input().touch_scroll_axes(id as u64))
            .map_or(0, |[x, y]| match (x, y) {
                (false, false) => -1,
                (true, false) => 1,
                (false, true) => 2,
                (true, true) => 3,
            }))
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSetTouchScrollAxes(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    id: i32,
    axes: i32,
) {
    if id >= 0 {
        let _ = with_view(token, |_, view| {
            if let Some(view) = view {
                view.input()
                    .set_host_scroll_axes(id as u64, [axes & 1 != 0, axes & 2 != 0]);
            }
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTakeScrollFling<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    id: i32,
    output: JFloatArray<'local>,
) -> i32 {
    if id < 0 || output.is_null() {
        return 0;
    }
    let (pending, sample) = with_view(token, |_, view| {
        Ok(view.as_mut().map_or((false, None), |view| {
            view.input().take_host_fling_handoff(id as u64)
        }))
    })
    .unwrap_or_default();
    if let Some(sample) = sample {
        env.with_env(|env| output.set_region(env, 0, &sample))
            .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
        i32::from(pending) | 2
    } else {
        i32::from(pending)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeCancelScrollFling(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    id: i32,
) {
    if id >= 0 {
        let _ = with_view(token, |_, view| {
            if let Some(view) = view {
                view.input().cancel_host_fling(id as u64);
            }
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeCancelContacts(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.input().pointer(EmbeddedPointer::Cancel);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeBeginTextMenu<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    x: f32,
    y: f32,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let menu = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .and_then(|view| view.input().begin_text_menu(EmbeddedPoint { x, y })))
            }),
        )?;
        java_text_menu(env, menu)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTakeTextMenu<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let menu = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view.as_mut().and_then(|view| view.input().take_text_menu()))
            }),
        )?;
        java_text_menu(env, menu)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

fn java_text_menu(
    env: &mut Env<'_>,
    menu: Option<EmbeddedTextMenu>,
) -> jni::errors::Result<jobject> {
    let Some(menu) = menu else {
        return Ok(std::ptr::null_mut());
    };
    Ok(env
        .new_object(
            jni_str!("dev/xrack/platform/XRackTextMenu"),
            jni_sig!("(JIFFFF)V"),
            &[
                JValue::Long(menu.session as i64),
                JValue::Int(menu.commands as i32),
                JValue::Float(menu.anchor.x),
                JValue::Float(menu.anchor.y),
                JValue::Float(menu.anchor.width),
                JValue::Float(menu.anchor.height),
            ],
        )?
        .into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTextMenuIsCurrent(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    session: i64,
) -> bool {
    with_view(token, |_, view| {
        Ok(view
            .as_mut()
            .is_some_and(|view| view.input().text_menu_is_current(session as u64)))
    })
    .unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTextMenuAction(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    session: i64,
    command: i32,
) -> bool {
    let Some(command) = EmbeddedTextCommand::from_code(command as u32) else {
        return false;
    };
    with_view(token, |_, view| {
        Ok(view
            .as_mut()
            .is_some_and(|view| view.input().text_menu_command(session as u64, command)))
    })
    .unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeDismissTextMenu(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    session: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.input().dismiss_text_menu(session as u64);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTakeClipboard<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let request = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view.as_mut().and_then(|view| {
                    let input = view.input();
                    let (request, html) = input.take_clipboard_request_with_html()?;
                    let wants = request.text.is_none() && input.wants_formatted_paste(request.id);
                    Some((request, html, wants))
                }))
            }),
        )?;
        let Some((request, html, wants)) = request else {
            return Ok(std::ptr::null_mut());
        };
        let html = html.map(|v| env.new_string(v)).transpose()?;
        let text = request
            .text
            .map(|value| env.new_string(value))
            .transpose()?;
        let null = JObject::null();
        let value = text.as_ref().map_or(&null, |text| text.as_ref());
        let markup = html.as_ref().map_or(&null, |s| s.as_ref());
        Ok(env
            .new_object(
                jni_str!("dev/xrack/platform/XRackClipboardRequest"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    JValue::Long(request.id as i64),
                    JValue::Object(value),
                    JValue::Object(markup),
                    JValue::Bool(wants),
                ],
            )?
            .into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeFinishClipboard<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    id: i64,
    success: bool,
    text: JString<'local>,
    html: JString<'local>,
) {
    env.with_env(|env| {
        let text = text.try_to_string(env)?;
        let html = (!html.is_null())
            .then(|| html.try_to_string(env))
            .transpose()?;
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    view.input().finish_clipboard_with_html(
                        id as u64,
                        success,
                        &text,
                        html.as_deref(),
                    );
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeEditor<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'_>,
    token: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let Some((editor, area)) = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view.as_mut().and_then(|view| {
                    let input = view.input();
                    let editor = input.editor()?;
                    Some((editor, input.ime_area()))
                }))
            }),
        )?
        else {
            return Ok(std::ptr::null_mut());
        };
        let [anchor, caret] = editor.selection;
        let [x, y, height] = area.map_or([0.0; 3], |rect| [rect.x, rect.y, rect.height]);
        let anchor = jni_result(env, i32::try_from(anchor).map_err(|e| e.to_string()))?;
        let caret = jni_result(env, i32::try_from(caret).map_err(|e| e.to_string()))?;
        let return_key = editor.return_key_code();
        let field_navigation = editor.navigation_flags();
        let purpose = editor.purpose_code();
        let assistance = editor.assistance.native_code();
        let text = env.new_string(editor.text)?;
        let result = env.new_object(
            jni_str!("dev/xrack/platform/XRackEditorState"),
            jni_sig!("(JLjava/lang/String;IIIZIIIIFFF)V"),
            &[
                JValue::Long(editor.session as i64),
                JValue::Object(text.as_ref()),
                JValue::Int(anchor),
                JValue::Int(caret),
                JValue::Int(editor.keyboard as i32),
                JValue::Bool(editor.multiline),
                JValue::Int(return_key.into()),
                JValue::Int(field_navigation.into()),
                JValue::Int(purpose.into()),
                JValue::Int(assistance.into()),
                JValue::Float(x),
                JValue::Float(y),
                JValue::Float(height),
            ],
        )?;
        Ok(result.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeAutofillFields<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'_>,
    token: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let fields = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .map_or_else(Vec::new, |view| view.input().autofill_fields()))
            }),
        )?;
        Ok(xrack_platform_winit::android_autofill_fields(env, &fields)?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeAutofillText<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    id: i32,
    text: JString<'local>,
) -> bool {
    env.with_env(|env| {
        let text = text.try_to_string(env)?;
        jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .is_some_and(|view| view.input().autofill_text(id, &text)))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeBackMode(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) -> i32 {
    with_view(token, |_, view| {
        Ok(view.as_mut().map_or(0, |view| view.input().back_mode()))
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeBackGesture(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    phase: i32,
    progress: f32,
) {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    let input = view.input();
                    match phase {
                        0 => input.begin_back_gesture(),
                        1 => input.cancel_back_gesture(),
                        2 => input.commit_back_gesture(),
                        4 => {
                            input.update_back_progress(progress);
                        }
                        _ => {}
                    }
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeHandleBack(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) -> bool {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view.as_mut().is_some_and(|view| view.input().handle_back()))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeFocus(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    focused: bool,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.input().set_focused(focused);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeApplicationState(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    code: i32,
    notify: bool,
) {
    if let (Ok(view), Some(application)) = (state(token), ApplicationState::from_mobile_code(code))
    {
        view.component
            .clone()
            .publish_application_state(application, notify);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeResetAccessibility(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
) {
    let _ = with_view(token, |_, view| {
        if let Some(view) = view {
            view.reset_accessibility();
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativePublishAccessibility<
    'local,
>(
    mut env: EnvUnowned<'local>,
    receiver: JObject<'local>,
    token: i64,
) {
    env.with_env(|env| {
        let result = with_view(token, |_, view| {
            if let Some(view) = view {
                view.publish_android_accessibility(env, &receiver, token)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        });
        jni_result(env, result)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeAccessibilityAction<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    id: i32,
    code: i32,
    value: JString<'local>,
    progress: f32,
) -> bool {
    env.with_env(|env| {
        let text = if value.is_null() {
            None
        } else {
            Some(value.try_to_string(env)?)
        };
        let Some(request) = android_embedded_action_request(id, code, text, progress) else {
            return Ok(false);
        };
        jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .is_some_and(|view| view.accessibility_action(request)))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeText<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    session: i64,
    expected: JString<'local>,
    text: JString<'local>,
    anchor: i32,
    caret: i32,
    marked_start: i32,
    marked_end: i32,
) -> bool {
    env.with_env(|env| {
        if anchor < 0 || caret < 0 || (marked_start < 0) != (marked_end < 0) {
            return Ok(false);
        }
        let expected = expected.try_to_string(env)?;
        let text = text.try_to_string(env)?;
        jni_result(
            env,
            with_view(token, |_, view| {
                let Some(view) = view else {
                    return Ok(false);
                };
                Ok(view.input().native_text_edit(EmbeddedTextEdit {
                    session: session as u64,
                    expected: &expected,
                    text: &text,
                    selection: [anchor as usize, caret as usize],
                    marked: (marked_start >= 0)
                        .then_some([marked_start as usize, marked_end as usize]),
                }))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeEditorAction(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    session: i64,
    action: i32,
) -> bool {
    let Some(action) = EmbeddedEditorAction::from_code(action as u32) else {
        return false;
    };
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .is_some_and(|view| view.input().native_editor_action(session as u64, action)))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeKey<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    key: JString<'local>,
    text: JString<'local>,
    modifiers: i32,
    pressed: bool,
    repeat: bool,
) -> bool {
    env.with_env(|env| {
        let key = key.try_to_string(env)?;
        let text = text.try_to_string(env)?;
        jni_result(
            env,
            with_view(token, |_, view| {
                let Some(view) = view else {
                    return Ok(false);
                };
                Ok(view.input().keyboard(
                    &KeyEvent {
                        key,
                        text,
                        modifiers: KeyModifiers {
                            shift: modifiers & 1 != 0,
                            control: modifiers & 2 != 0,
                            alt: modifiers & 4 != 0,
                            meta: modifiers & 8 != 0,
                            primary: modifiers & 2 != 0,
                        },
                        repeat,
                    },
                    pressed,
                ))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeCancelKeys<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
) {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    view.input().cancel_keyboard();
                }
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSaveState<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    properties: JObjectArray<'local>,
) -> jni::sys::jbyteArray {
    env.with_env(|env| -> jni::errors::Result<jni::sys::jbyteArray> {
        let names = (0..properties.len(env)?)
            .map(|index| {
                env.with_local_frame(4, |env| {
                    let value = properties.get_element(env, index)?;
                    env.cast_local::<JString>(value)?.try_to_string(env)
                })
            })
            .collect::<jni::errors::Result<Vec<_>>>()?;
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let saved =
            state(token).and_then(|state| xrack_host::state::save(&state.component, &names));
        let saved = jni_result(env, saved)?;
        Ok(env.byte_array_from_slice(saved.as_bytes())?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeGetValue<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    property: JString<'local>,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let property = property.try_to_string(env)?;
        let value = state(token).and_then(|state| {
            let (target, property) = xrack_host::member(&state.component, &property)?;
            target
                .get_snapshot(property)
                .map_err(|error| error.to_string())
        });
        let value = jni_result(env, value)?;
        Ok(to_java(env, &value)?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeSetValue<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    property: JString<'local>,
    value: JObject<'local>,
) {
    env.with_env(|env| {
        let property = property.try_to_string(env)?;
        let value = from_java(env, value)?;
        jni_result(
            env,
            state(token).and_then(|state| {
                let (target, property) = xrack_host::member(&state.component, &property)?;
                target
                    .set(property, value)
                    .map_err(|error| error.to_string())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeInvoke<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    arguments: JObjectArray<'local>,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let name = name.try_to_string(env)?;
        let arguments = from_java_array(env, &arguments)?;
        let value = jni_result(
            env,
            state(token).and_then(|state| {
                let (target, name) = xrack_host::member(&state.component, &name)?;
                target
                    .invoke(name, &arguments)
                    .map_err(|error| error.to_string())
            }),
        )?;
        Ok(value
            .as_ref()
            .map_or_else(|| Ok(JObject::null()), |value| to_java(env, value))?
            .into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeOn<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    callback: JObject<'local>,
    subscription: i64,
) {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let vm = env.get_java_vm()?;
        let callback = env.new_global_ref(&callback)?;
        let handler = Rc::new(move |arguments: &[Value]| {
            vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<_> {
                let result = (|| {
                    let args = to_java_array(env, arguments)?;
                    let returned = env
                        .call_method(
                            &callback,
                            jni_str!("dispatch"),
                            jni_sig!("([Ljava/lang/Object;)Ljava/lang/Object;"),
                            &[JValue::Object(args.as_ref())],
                        )?
                        .l()?;
                    if returned.is_null() {
                        Ok(None)
                    } else {
                        from_java(env, returned).map(Some)
                    }
                })();
                Ok(result.map_err(|error| callback_error(env, error)))
            })
            .map_err(|error| error.to_string())?
        });
        jni_result(
            env,
            state(token).and_then(|state| {
                let (target, name) = xrack_host::member(&state.component, &name)?;
                if subscription == 0 {
                    return target.on(name, handler).map_err(|e| e.to_string());
                }
                let connection = target
                    .connect_host(name, handler)
                    .map_err(|e| e.to_string())?;
                state
                    .connections
                    .borrow_mut()
                    .insert(subscription, connection);
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeObserve<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    subscription: i64,
    wake: JObject<'local>,
) {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let vm = env.get_java_vm()?;
        let wake = env.new_global_ref(&wake)?;
        jni_result(
            env,
            state(token).and_then(|state| {
                let watch =
                    xrack_host::PropertyObservation::new(&state.component, &name, move || {
                        // Runnable posts to the main Looper. It never calls the user's
                        // listener inside a Rust write or while the view is borrowed.
                        let result =
                            vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<_> {
                                Ok(env
                                    .call_method(&wake, jni_str!("run"), jni_sig!("()V"), &[])
                                    .map(|_| ())
                                    .map_err(|error| callback_error(env, error)))
                            });
                        match result {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => eprintln!("XRack property notification: {error}"),
                            Err(error) => eprintln!("XRack property notification: {error}"),
                        }
                    })?;
                state
                    .observations
                    .borrow_mut()
                    .insert(subscription, Rc::new(watch));
                Ok(())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeReadObservation<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    subscription: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let value = state(token).and_then(|view| {
            let watch = view
                .observations
                .borrow()
                .get(&subscription)
                .cloned()
                .ok_or("XRack observation was disconnected")?;
            watch.read()
        });
        let value = jni_result(env, value)?;
        Ok(to_java(env, &value)?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeDisconnect<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    subscription: i64,
) {
    env.with_env(|env| {
        jni_result(
            env,
            state(token).map(|view| {
                let observation = view.observations.borrow_mut().remove(&subscription);
                drop(observation);
                let connection = view.connections.borrow_mut().remove(&subscription);
                drop(connection);
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

fn callback_error(env: &mut Env<'_>, error: jni::errors::Error) -> String {
    if !env.exception_check() {
        return error.to_string();
    }
    let exception = env.exception_occurred();
    env.exception_clear();
    let message = exception.and_then(|value| {
        let message = env
            .call_method(
                &value,
                jni_str!("toString"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        env.cast_local::<JString>(message)
            .ok()?
            .try_to_string(env)
            .ok()
    });
    if env.exception_check() {
        env.exception_clear();
    }
    message.unwrap_or_else(|| error.to_string())
}
