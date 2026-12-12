mod dialog;
mod file_drop;
mod web_view;

use jni::{
    Env, EnvUnowned, jni_sig, jni_str,
    objects::{JByteArray, JFloatArray, JLongArray, JObject, JObjectArray, JString, JValue},
    strings::JNIString,
    sys::{JNIEnv, jboolean, jobject},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
};
use xrack_interpreter::{Instance, RecordRowEdit, load_mlir_file};
use xrack_platform_winit::{
    EmbeddedAppearance, EmbeddedEditorAction, EmbeddedFontScale, EmbeddedPoint, EmbeddedPointer,
    EmbeddedPresent, EmbeddedRect, EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTextMenu,
    EmbeddedTouchPhase, MobileEmbeddedView, MobileSurfaceTarget, android_embedded_action_request,
    android_sampled_font_scale, measure_embedded_component,
};
use xrack_runtime::{
    ApplicationState, Color, ColorScheme, Component, Date, KeyEvent, KeyModifiers, LayoutDirection,
    Length, LocaleContext, RecordList, RecordValue, Time, Value,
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

pub(super) fn jni_result<T>(env: &mut Env<'_>, result: Result<T>) -> jni::errors::Result<T> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            env.throw_new(
                jni_str!("java/lang/IllegalStateException"),
                JNIString::from(error),
            )?;
            Err(jni::errors::Error::JavaException)
        }
    }
}

fn extent(width: i32, height: i32) -> Result<[u32; 2]> {
    Ok([
        u32::try_from(width).map_err(|error| error.to_string())?,
        u32::try_from(height).map_err(|error| error.to_string())?,
    ])
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeOpen<'local>(
    mut env: EnvUnowned<'local>,
    view: JObject<'local>,
    path: JString<'local>,
    component: JString<'local>,
    saved: JByteArray<'local>,
    preferred_locales: JString<'local>,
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
        let open = || {
            let program = load_mlir_file(path).map_err(|error| error.to_string())?;
            let locale = LocaleContext::default();
            locale.set_system_locales(tags.split(','));
            let instance = xrack_mobile_state::open_with_locale(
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
                *view = Some(MobileEmbeddedView::new(
                    component.clone(),
                    target,
                    pixels,
                    scale,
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
    env.with_env(|env| {
        jni_result(
            env,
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
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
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
) -> i32 {
    if id < 0 || !x.is_finite() || !y.is_finite() {
        return 0;
    }
    let point = EmbeddedPoint { x, y };
    let sends_scroll = !scroll_output.is_null();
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
                motion[..2].copy_from_slice(&input.host_scroll_fling(id as u64));
            }
            input.touch(id as u64, phase, point);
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
                Ok(view
                    .as_mut()
                    .and_then(|view| view.input().take_clipboard_request()))
            }),
        )?;
        let Some(request) = request else {
            return Ok(std::ptr::null_mut());
        };
        let text = request
            .text
            .map(|value| env.new_string(value))
            .transpose()?;
        let null = JObject::null();
        let value = text.as_ref().map_or(&null, |text| text.as_ref());
        Ok(env
            .new_object(
                jni_str!("dev/xrack/platform/XRackClipboardRequest"),
                jni_sig!("(JLjava/lang/String;)V"),
                &[JValue::Long(request.id as i64), JValue::Object(value)],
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
) {
    env.with_env(|env| {
        let text = text.try_to_string(env)?;
        jni_result(
            env,
            with_view(token, |_, view| {
                if let Some(view) = view {
                    view.input().finish_clipboard(id as u64, success, &text);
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
        let Some(editor) = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view.as_mut().and_then(|view| view.input().editor()))
            }),
        )?
        else {
            return Ok(std::ptr::null_mut());
        };
        let [anchor, caret] = editor.selection;
        let anchor = jni_result(env, i32::try_from(anchor).map_err(|e| e.to_string()))?;
        let caret = jni_result(env, i32::try_from(caret).map_err(|e| e.to_string()))?;
        let return_key = editor.return_key_code();
        let field_navigation = editor.navigation_flags();
        let purpose = editor.purpose_code();
        let assistance = editor.assistance.native_code();
        let text = env.new_string(editor.text)?;
        let result = env.new_object(
            jni_str!("dev/xrack/platform/XRackEditorState"),
            jni_sig!("(JLjava/lang/String;IIIZIIII)V"),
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
            state(token).and_then(|state| xrack_mobile_state::save(&state.component, &names));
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
            state
                .component
                .get_snapshot(&property)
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
                state
                    .component
                    .set(&property, value)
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
                state
                    .component
                    .invoke(&name, &arguments)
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
                state
                    .component
                    .on(&name, handler)
                    .map_err(|error| error.to_string())
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelCount<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
) -> i32 {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let count = state(token).and_then(|state| {
            let list = state
                .component
                .record_model(&name)
                .map_err(|error| error.to_string())?;
            i32::try_from(list.model().len()).map_err(|error| error.to_string())
        });
        jni_result(env, count)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelRow<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    index: i32,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let name = name.try_to_string(env)?;
        let row = state(token).and_then(|state| {
            let index = usize::try_from(index).map_err(|_| "negative XRack model index")?;
            let list = state
                .component
                .record_model(&name)
                .map_err(|error| error.to_string())?;
            list.model()
                .row(index)
                .ok_or_else(|| "XRack model index out of bounds".into())
        });
        let row = jni_result(env, row)?;
        Ok(to_java(env, &Value::Record(row))?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelKey<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    index: i32,
) -> JLongArray<'local> {
    env.with_env(|env| -> jni::errors::Result<_> {
        let name = name.try_to_string(env)?;
        let result = state(token).and_then(|state| {
            let index = usize::try_from(index).map_err(|_| "negative XRack model index")?;
            state
                .component
                .record_model_row_key(&name, index)
                .map_err(|error| error.to_string())
        });
        let key = jni_result(env, result)?.into_parts();
        let output = env.new_long_array(3)?;
        output.set_region(env, 0, &key.map(|part| part as i64))?;
        Ok(output)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelIndexOfKey<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    model: i64,
    row: i64,
    scope: i64,
) -> i32 {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let key = xrack_runtime::RowKey::from_parts([model as u64, row as u64, scope as u64]);
        let result = state(token).and_then(|state| {
            let index = state
                .component
                .record_model_row_index(&name, key)
                .map_err(|error| error.to_string())?;
            index
                .map(i32::try_from)
                .transpose()
                .map(|index| index.unwrap_or(-1))
                .map_err(|error| error.to_string())
        });
        jni_result(env, result)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeModelEdit<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    name: JString<'local>,
    action: i32,
    index: i32,
    destination: i32,
    row: JObject<'local>,
) {
    env.with_env(|env| {
        let name = name.try_to_string(env)?;
        let index = jni_result(
            env,
            usize::try_from(index).map_err(|_| "negative XRack model index".into()),
        )?;
        let edit = match action {
            0 | 1 => {
                let Value::Record(row) = from_java(env, row)? else {
                    return Err(jni::errors::Error::WrongObjectType);
                };
                if action == 0 {
                    RecordRowEdit::Insert(index, row)
                } else {
                    RecordRowEdit::Replace(index, row)
                }
            }
            2 => RecordRowEdit::Remove(index),
            3 => {
                let to = jni_result(
                    env,
                    usize::try_from(destination)
                        .map_err(|_| "negative XRack model destination".into()),
                )?;
                RecordRowEdit::Move { from: index, to }
            }
            _ => return jni_result(env, Err("unknown XRack model edit".into())),
        };
        jni_result(
            env,
            state(token).and_then(|state| {
                state
                    .component
                    .edit_record_rows(&name, edit)
                    .map_err(|error| error.to_string())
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

fn to_java<'local>(env: &mut Env<'local>, value: &Value) -> jni::errors::Result<JObject<'local>> {
    match value {
        Value::Bool(value) => env
            .call_static_method(
                jni_str!("java/lang/Boolean"),
                jni_str!("valueOf"),
                jni_sig!("(Z)Ljava/lang/Boolean;"),
                &[JValue::Bool(*value)],
            )?
            .l(),
        Value::Int(value) => env
            .call_static_method(
                jni_str!("java/lang/Long"),
                jni_str!("valueOf"),
                jni_sig!("(J)Ljava/lang/Long;"),
                &[JValue::Long(*value)],
            )?
            .l(),
        Value::Float(value) => env
            .call_static_method(
                jni_str!("java/lang/Double"),
                jni_str!("valueOf"),
                jni_sig!("(D)Ljava/lang/Double;"),
                &[JValue::Double(*value)],
            )?
            .l(),
        Value::String(value) => Ok(env.new_string(value)?.into()),
        Value::Length(Length(pixels)) => env.new_object(
            jni_str!("dev/xrack/platform/XRackNativeLength"),
            jni_sig!("(D)V"),
            &[JValue::Double(*pixels)],
        ),
        Value::Color(Color(rgba)) => env.new_object(
            jni_str!("dev/xrack/platform/XRackNativeColor"),
            jni_sig!("(I)V"),
            &[JValue::Int(*rgba as i32)],
        ),
        Value::Date(date) => env.new_object(
            jni_str!("dev/xrack/platform/XRackNativeDate"),
            jni_sig!("(III)V"),
            &[
                JValue::Int(date.year as i32),
                JValue::Int(date.month as i32),
                JValue::Int(date.day as i32),
            ],
        ),
        Value::Time(time) => env.new_object(
            jni_str!("dev/xrack/platform/XRackNativeTime"),
            jni_sig!("(III)V"),
            &[
                JValue::Int(time.hour as i32),
                JValue::Int(time.minute as i32),
                JValue::Int(time.second as i32),
            ],
        ),
        Value::Record(record) => {
            let fields = record.fields();
            let length =
                i32::try_from(fields.len()).map_err(|_| jni::errors::Error::WrongObjectType)?;
            let names =
                env.new_object_array(length, jni_str!("java/lang/String"), JObject::null())?;
            let values =
                env.new_object_array(length, jni_str!("java/lang/Object"), JObject::null())?;
            for (index, (name, value)) in fields.enumerate() {
                env.with_local_frame(16, |env| -> jni::errors::Result<()> {
                    let name = env.new_string(name)?;
                    let value = to_java(env, value)?;
                    names.set_element(env, index, &name)?;
                    values.set_element(env, index, &value)
                })?;
            }
            let ty = env.new_string(record.name())?;
            env.new_object(
                jni_str!("dev/xrack/platform/XRackNativeRecord"),
                jni_sig!("(Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/Object;)V"),
                &[
                    JValue::Object(ty.as_ref()),
                    JValue::Object(names.as_ref()),
                    JValue::Object(values.as_ref()),
                ],
            )
        }
        Value::IntList(values) => {
            java_list(env, "int", values.iter().copied().map(Value::Int).collect())
        }
        Value::IntModel(values) => java_list(
            env,
            "int",
            values.snapshot().into_iter().map(Value::Int).collect(),
        ),
        Value::StringList(values) => java_list(
            env,
            "string",
            values.iter().cloned().map(Value::String).collect(),
        ),
        Value::StringModel(values) => java_list(
            env,
            "string",
            values.snapshot().into_iter().map(Value::String).collect(),
        ),
        Value::RecordList(values) => java_list(
            env,
            values.name(),
            values
                .model()
                .snapshot()
                .into_iter()
                .map(Value::Record)
                .collect(),
        ),
        _ => Err(jni::errors::Error::WrongObjectType),
    }
}

fn to_java_array<'local>(
    env: &mut Env<'local>,
    values: &[Value],
) -> jni::errors::Result<JObjectArray<'local>> {
    let len = i32::try_from(values.len()).map_err(|_| jni::errors::Error::WrongObjectType)?;
    let array = env.new_object_array(len, jni_str!("java/lang/Object"), JObject::null())?;
    for (index, value) in values.iter().enumerate() {
        env.with_local_frame(16, |env| -> jni::errors::Result<()> {
            let value = to_java(env, value)?;
            array.set_element(env, index, &value)
        })?;
    }
    Ok(array)
}

fn java_list<'local>(
    env: &mut Env<'local>,
    name: &str,
    values: Vec<Value>,
) -> jni::errors::Result<JObject<'local>> {
    let ty = env.new_string(name)?;
    let values = to_java_array(env, &values)?;
    env.new_object(
        jni_str!("dev/xrack/platform/XRackNativeList"),
        jni_sig!("(Ljava/lang/String;[Ljava/lang/Object;)V"),
        &[JValue::Object(ty.as_ref()), JValue::Object(values.as_ref())],
    )
}

fn from_java_array(env: &mut Env<'_>, array: &JObjectArray<'_>) -> jni::errors::Result<Vec<Value>> {
    (0..array.len(env)?)
        .map(|index| {
            env.with_local_frame(16, |env| {
                let value = array.get_element(env, index)?;
                from_java(env, value)
            })
        })
        .collect()
}

fn from_java(env: &mut Env<'_>, value: JObject<'_>) -> jni::errors::Result<Value> {
    if value.is_null() {
        return Err(jni::errors::Error::WrongObjectType);
    }
    if env.is_instance_of(&value, jni_str!("java/lang/String"))? {
        return Ok(Value::String(
            env.cast_local::<JString>(value)?.try_to_string(env)?,
        ));
    }
    if env.is_instance_of(&value, jni_str!("java/lang/Long"))? {
        return Ok(Value::Int(
            env.call_method(&value, jni_str!("longValue"), jni_sig!("()J"), &[])?
                .j()?,
        ));
    }
    if env.is_instance_of(&value, jni_str!("java/lang/Double"))? {
        return Ok(Value::Float(
            env.call_method(&value, jni_str!("doubleValue"), jni_sig!("()D"), &[])?
                .d()?,
        ));
    }
    if env.is_instance_of(&value, jni_str!("java/lang/Boolean"))? {
        return Ok(Value::Bool(
            env.call_method(&value, jni_str!("booleanValue"), jni_sig!("()Z"), &[])?
                .z()?,
        ));
    }
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeLength"))? {
        let pixels = env
            .call_method(&value, jni_str!("getPixels"), jni_sig!("()D"), &[])?
            .d()?;
        return Ok(Value::Length(Length(pixels)));
    }
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeColor"))? {
        let rgba = env
            .call_method(&value, jni_str!("getRgba"), jni_sig!("()I"), &[])?
            .i()?;
        return Ok(Value::Color(Color(rgba as u32)));
    }
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeDate"))? {
        let year = env
            .call_method(&value, jni_str!("getYear"), jni_sig!("()I"), &[])?
            .i()?;
        let month = env
            .call_method(&value, jni_str!("getMonth"), jni_sig!("()I"), &[])?
            .i()?;
        let day = env
            .call_method(&value, jni_str!("getDay"), jni_sig!("()I"), &[])?
            .i()?;
        return Date::new(i64::from(year), i64::from(month), i64::from(day))
            .map(Value::Date)
            .ok_or(jni::errors::Error::WrongObjectType);
    }
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeTime"))? {
        let hour = env
            .call_method(&value, jni_str!("getHour"), jni_sig!("()I"), &[])?
            .i()?;
        let minute = env
            .call_method(&value, jni_str!("getMinute"), jni_sig!("()I"), &[])?
            .i()?;
        let second = env
            .call_method(&value, jni_str!("getSecond"), jni_sig!("()I"), &[])?
            .i()?;
        return Time::new(i64::from(hour), i64::from(minute), i64::from(second))
            .map(Value::Time)
            .ok_or(jni::errors::Error::WrongObjectType);
    }
    let record = env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeRecord"))?;
    if record || env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackNativeList"))? {
        let name = env
            .call_method(
                &value,
                jni_str!("getType"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let name = env.cast_local::<JString>(name)?.try_to_string(env)?;
        let items = env
            .call_method(
                &value,
                jni_str!("getValues"),
                jni_sig!("()[Ljava/lang/Object;"),
                &[],
            )?
            .l()?;
        let items = env.cast_local::<JObjectArray>(items)?;
        let items = from_java_array(env, &items)?;
        if record {
            let fields = env
                .call_method(
                    &value,
                    jni_str!("getNames"),
                    jni_sig!("()[Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let fields = env.cast_local::<JObjectArray>(fields)?;
            if fields.len(env)? != items.len() {
                return Err(jni::errors::Error::WrongObjectType);
            }
            let count = items.len();
            let fields = items
                .into_iter()
                .enumerate()
                .map(|(index, value)| {
                    env.with_local_frame(16, |env| {
                        let field = fields.get_element(env, index)?;
                        Ok((env.cast_local::<JString>(field)?.try_to_string(env)?, value))
                    })
                })
                .collect::<jni::errors::Result<BTreeMap<_, _>>>()?;
            if fields.len() != count {
                return Err(jni::errors::Error::WrongObjectType);
            }
            return Ok(Value::Record(RecordValue::new(name, fields)));
        }
        return typed_list(name, items);
    }
    Err(jni::errors::Error::WrongObjectType)
}

fn typed_list(name: String, items: Vec<Value>) -> jni::errors::Result<Value> {
    let invalid = || jni::errors::Error::WrongObjectType;
    match name.as_str() {
        "int" => items
            .into_iter()
            .map(|value| match value {
                Value::Int(value) => Ok(value),
                _ => Err(invalid()),
            })
            .collect::<jni::errors::Result<_>>()
            .map(Value::IntList),
        "string" => items
            .into_iter()
            .map(|value| match value {
                Value::String(value) => Ok(value),
                _ => Err(invalid()),
            })
            .collect::<jni::errors::Result<_>>()
            .map(Value::StringList),
        _ => {
            let rows = items
                .into_iter()
                .map(|value| match value {
                    Value::Record(row) if row.name() == name => Ok(row),
                    _ => Err(invalid()),
                })
                .collect::<jni::errors::Result<_>>()?;
            Ok(Value::RecordList(RecordList::new(name, rows)))
        }
    }
}
