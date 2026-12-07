use super::with_view;
use jni::{
    EnvUnowned,
    objects::{JObject, JObjectArray, JString},
};
use xrack_platform_winit::EmbeddedPoint;

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeHasFileDropTargets(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    handle: i64,
) -> bool {
    with_view(handle, |_, view| {
        Ok(view
            .as_ref()
            .is_some_and(|view| view.has_android_file_drop_targets()))
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeOfferFileDrop(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    handle: i64,
    sequence: i64,
    x: f32,
    y: f32,
    drop: bool,
) -> bool {
    with_view(handle, |_, view| {
        Ok(view.as_mut().is_some_and(|view| {
            view.offer_android_file_drop(sequence as u64, EmbeddedPoint { x, y }, drop)
        }))
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeLeaveFileDrop(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    handle: i64,
    sequence: i64,
) {
    let _ = with_view(handle, |_, view| {
        if let Some(view) = view {
            view.leave_android_file_drop(sequence as u64)
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeFinishFileDrop<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: i64,
    sequence: i64,
    paths: JObjectArray<'local, JString<'local>>,
    error: JString<'local>,
) -> bool {
    env.with_env(|env| -> jni::errors::Result<bool> {
        let result = if error.is_null() {
            let paths = (0..paths.len(env)?)
                .map(|index| paths.get_element(env, index)?.try_to_string(env))
                .collect::<jni::errors::Result<Vec<_>>>()?;
            Ok(paths)
        } else {
            Err(error.try_to_string(env)?)
        };
        Ok(with_view(handle, |_, view| {
            Ok(view
                .as_mut()
                .is_some_and(|view| view.finish_android_file_drop(sequence as u64, result)))
        })
        .unwrap_or_default())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
