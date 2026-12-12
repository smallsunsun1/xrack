use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str,
    objects::{JClass, JObject, JValue},
    refs::Global,
};
use std::{
    ffi::c_void,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

struct AndroidFocus {
    vm: JavaVM,
    class: Global<JClass<'static>>,
    application: Global<JObject<'static>>,
}

static HOST: OnceLock<AndroidFocus> = OnceLock::new();
static INTERRUPTIONS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn interruption_generation() -> u32 {
    INTERRUPTIONS.load(Ordering::Acquire)
}

extern "system" fn audio_interrupted(_: EnvUnowned<'_>, _: JClass<'_>) {
    INTERRUPTIONS.fetch_add(1, Ordering::AcqRel);
}

pub fn register_android_focus(env: &mut Env<'_>, context: &JObject<'_>) -> jni::errors::Result<()> {
    if HOST.get().is_some() {
        return Ok(());
    }
    let application = env
        .call_method(
            context,
            jni_str!("getApplicationContext"),
            jni_sig!("()Landroid/content/Context;"),
            &[],
        )?
        .l()?;
    let loader = env
        .call_method(
            &application,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let class_name = env.new_string("dev.xrack.platform.XRackAudioFocus")?;
    let class = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(class_name.as_ref())],
        )?
        .l()?;
    let class = env.cast_local::<JClass>(class)?;
    // SAFETY: This is the JVM signature of XRackAudioFocus.audioInterrupted().
    let method = unsafe {
        NativeMethod::from_raw_parts(
            jni_str!("audioInterrupted"),
            jni_str!("()V"),
            audio_interrupted as *mut c_void,
        )
    };
    // SAFETY: method describes the Kotlin static native method above.
    unsafe { env.register_native_methods(&class, &[method])? };
    let _ = HOST.set(AndroidFocus {
        vm: env.get_java_vm()?,
        class: env.new_global_ref(&class)?,
        application: env.new_global_ref(&application)?,
    });
    Ok(())
}

pub(crate) struct AudioFocusLease {
    id: i64,
    generation: u32,
}

impl AudioFocusLease {
    #[cfg(feature = "ffmpeg")]
    pub(crate) fn acquire() -> Result<Self, &'static str> {
        Self::request(false)
    }

    pub(crate) fn acquire_voice() -> Result<Self, &'static str> {
        Self::request(true)
    }

    fn request(voice: bool) -> Result<Self, &'static str> {
        let host = HOST
            .get()
            .ok_or("Android audio focus requires an XRack host context")?;
        let generation = interruption_generation();
        host.vm
            .attach_current_thread_for_scope(|env| {
                env.call_static_method(
                    &host.class,
                    if voice {
                        jni_str!("acquireVoice")
                    } else {
                        jni_str!("acquire")
                    },
                    jni_sig!("(Landroid/content/Context;)J"),
                    &[JValue::Object(host.application.as_ref())],
                )?
                .j()
            })
            .ok()
            .filter(|id| *id != 0)
            .map(|id| Self { id, generation })
            .ok_or("Android did not grant audio focus")
    }

    pub(crate) fn is_current(&self) -> bool {
        self.generation == interruption_generation()
    }
}

impl Drop for AudioFocusLease {
    fn drop(&mut self) {
        if let Some(host) = HOST.get() {
            let _ = host.vm.attach_current_thread_for_scope(|env| {
                env.call_static_method(
                    &host.class,
                    jni_str!("release"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(self.id)],
                )?;
                Ok::<_, jni::errors::Error>(())
            });
        }
    }
}
