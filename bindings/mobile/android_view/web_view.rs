use super::{jni_result, with_view};
use jni::{
    EnvUnowned,
    objects::{JIntArray, JObject, JString},
    sys::jboolean,
};

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeViewRegion<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: i64,
    anchor: JString<'local>,
    output: JIntArray<'local>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let anchor = anchor.try_to_string(env)?;
        let region = jni_result(
            env,
            with_view(handle, |_, view| {
                Ok(view
                    .as_ref()
                    .and_then(|view| view.native_region_pixels(&anchor)))
            }),
        )?;
        let Some(region) = region else {
            return Ok(false);
        };
        output.set_region(env, 0, &region)?;
        Ok(true)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeWebOrigin<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    url: JString<'local>,
) -> JString<'local> {
    env.with_env(|env| {
        let url = url.try_to_string(env)?;
        let origin = jni_result(env, xrack_platform_winit::android_web_origin(&url))?;
        env.new_string(origin)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeWebMessageScript<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    origin: JString<'local>,
    message: JString<'local>,
) -> JString<'local> {
    env.with_env(|env| {
        let origin = origin.try_to_string(env)?;
        let message = message.try_to_string(env)?;
        let script = jni_result(
            env,
            xrack_platform_winit::android_web_message_script(&origin, &message),
        )?;
        env.new_string(script)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeWebPlacement<'local>(
    env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: i64,
    anchor: JString<'local>,
) -> JIntArray<'local> {
    placement(
        env,
        handle,
        anchor,
        xrack_platform_winit::MobileEmbeddedView::web_view_placement,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeFileDragPlacement<'local>(
    env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: i64,
    anchor: JString<'local>,
) -> JIntArray<'local> {
    placement(
        env,
        handle,
        anchor,
        xrack_platform_winit::MobileEmbeddedView::file_drag_placement,
    )
}

fn placement<'local>(
    mut env: EnvUnowned<'local>,
    handle: i64,
    anchor: JString<'local>,
    bounds: impl FnOnce(&xrack_platform_winit::MobileEmbeddedView, &str) -> Option<[i32; 4]>,
) -> JIntArray<'local> {
    env.with_env(|env| -> jni::errors::Result<_> {
        let anchor = anchor.try_to_string(env)?;
        let placement = jni_result(
            env,
            with_view(handle, |_, view| {
                Ok(view.as_ref().and_then(|view| bounds(view, &anchor)))
            }),
        )?;
        let Some(placement) = placement else {
            return Ok(JIntArray::null());
        };
        let result = env.new_int_array(4)?;
        result.set_region(env, 0, &placement)?;
        Ok(result)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
