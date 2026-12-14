mod browser_authorization;
mod services;
mod state_store;
mod view;
mod voice;

use jni::{
    Env, JavaVM, jni_sig, jni_str,
    objects::{JObject, JString, JValue},
    refs::Global,
    strings::JNIString,
};
use std::path::PathBuf;
use xrack_platform_winit::{AndroidApp, run_android};

fn jni_result<T>(env: &mut Env<'_>, result: Result<T, String>) -> jni::errors::Result<T> {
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

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if let Err(error) = open(app) {
        eprintln!("XRack SDK: {error}");
    }
}

fn open(app: AndroidApp) -> Result<(), String> {
    let (module, component) = launch_arguments(&app)?;
    let program = xrack_interpreter::load_mlir_file(module).map_err(|error| error.to_string())?;
    let instance = program
        .create(&component)
        .map_err(|error| error.to_string())?;
    run_android(app, move |desktop| desktop.open(instance).map(|_| ()))
}

fn launch_arguments(app: &AndroidApp) -> Result<(PathBuf, String), String> {
    // SAFETY: AndroidApp owns the VM and keeps the Activity reference valid.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let raw = app.activity_as_ptr().cast();
    let (path, component) = vm
        .attach_current_thread_for_scope(|env| -> jni::errors::Result<_> {
            // SAFETY: The borrowed global reference is valid for this JNI frame.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            let intent = env
                .call_method(
                    activity.as_ref(),
                    jni_str!("getIntent"),
                    jni_sig!("()Landroid/content/Intent;"),
                    &[],
                )?
                .l()?;
            Ok((
                extra(env, &intent, "dev.xrack.sdk.module")?,
                extra(env, &intent, "dev.xrack.sdk.component")?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let path = path.ok_or("Launch XRack with XRackSdk.createIntent and a compiled module.")?;
    let component = component.ok_or("The launch intent has no exported XRack component.")?;
    Ok((PathBuf::from(path), component))
}

fn extra(
    env: &mut Env<'_>,
    intent: &JObject<'_>,
    key: &str,
) -> jni::errors::Result<Option<String>> {
    let key = env.new_string(key)?;
    let value = env
        .call_method(
            intent,
            jni_str!("getStringExtra"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(key.as_ref())],
        )?
        .l()?;
    if value.is_null() {
        return Ok(None);
    }
    env.cast_local::<JString>(value)?
        .try_to_string(env)
        .map(Some)
}
