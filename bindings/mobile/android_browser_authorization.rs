//! JNI for the SDK's single-use OAuth authorization.
use jni::{
    EnvUnowned,
    objects::{JObject, JObjectArray, JString},
    sys::{jlong, jobjectArray, jstring},
};
use xrack_platform_winit::oauth::{AuthorizationResponse, BrowserAuthorization};

use crate::android_view::jni_result;

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackBrowserAuthorizationNative_begin<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    endpoint: JString<'local>,
    client_id: JString<'local>,
    redirect_uri: JString<'local>,
    scope: JString<'local>,
) -> jlong {
    env.with_env(|env| -> jni::errors::Result<jlong> {
        let flow = BrowserAuthorization::begin(
            &endpoint.try_to_string(env)?,
            &client_id.try_to_string(env)?,
            &redirect_uri.try_to_string(env)?,
            &scope.try_to_string(env)?,
        );
        let flow = jni_result(env, flow.map_err(str::to_string))?;
        Ok(Box::into_raw(Box::new(flow)) as jlong)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackBrowserAuthorizationNative_url<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: jlong,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        // SAFETY: The Kotlin owner serializes access and keeps this Box live.
        let flow = unsafe { (handle as *const BrowserAuthorization).as_ref() };
        let flow = jni_result(
            env,
            flow.ok_or_else(|| "Browser authorization is closed.".into()),
        )?;
        Ok(env.new_string(flow.authorization_url())?.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackBrowserAuthorizationNative_receive<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    handle: jlong,
    callback: JString<'local>,
) -> jobjectArray {
    env.with_env(|env| -> jni::errors::Result<jobjectArray> {
        // SAFETY: The Kotlin owner serializes access and keeps this Box live.
        let flow = unsafe { (handle as *mut BrowserAuthorization).as_mut() };
        let flow = jni_result(
            env,
            flow.ok_or_else(|| "Browser authorization is closed.".into()),
        )?;
        let Some(response) = flow.receive(&callback.try_to_string(env)?) else {
            return Ok(std::ptr::null_mut());
        };
        let fields = match &response {
            AuthorizationResponse::Code(code) => [
                "code",
                code.code.as_str(),
                code.verifier.as_str(),
                code.redirect_uri.as_str(),
            ],
            AuthorizationResponse::Denied(error) => ["denied", error.as_str(), "", ""],
        };
        let array = JObjectArray::<JString>::new(env, fields.len(), JString::null())?;
        for (index, field) in fields.into_iter().enumerate() {
            let value = env.new_string(field)?;
            array.set_element(env, index, &value)?;
        }
        Ok(array.into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackBrowserAuthorizationNative_drop(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: The Kotlin owner releases the pointer once after excluding further calls.
        drop(unsafe { Box::from_raw(handle as *mut BrowserAuthorization) });
    }
}
