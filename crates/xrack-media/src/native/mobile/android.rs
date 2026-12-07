use crate::ff::XrackTlsCertificate;
use jni::{
    Env, JavaVM, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
};
use std::{ffi::CStr, os::raw::c_char, slice, sync::OnceLock};

static ANDROID_VM: OnceLock<JavaVM> = OnceLock::new();

pub fn set_android_tls_vm(vm: JavaVM) {
    let _ = ANDROID_VM.set(vm);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xrack_android_verify_media_tls(
    host: *const c_char,
    chain: *const XrackTlsCertificate,
    count: usize,
) -> i32 {
    let Some(vm) = ANDROID_VM.get() else {
        return 0;
    };
    if host.is_null() || chain.is_null() || !(1..=32).contains(&count) {
        return 0;
    }
    // SAFETY: The C verifier owns the host and the bounded DER buffers for this call.
    let (host, chain) = unsafe { (CStr::from_ptr(host), slice::from_raw_parts(chain, count)) };
    let Ok(host) = host.to_str() else {
        return 0;
    };
    let verified = vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<bool> {
        let result = env.with_local_frame(24, |env| verify_chain(env, host, chain));
        if env.exception_check() {
            env.exception_clear();
            return Ok(false);
        }
        Ok(result.is_ok())
    });
    i32::from(verified.unwrap_or(false))
}

fn verify_chain(
    env: &mut Env<'_>,
    host: &str,
    chain: &[XrackTlsCertificate],
) -> jni::errors::Result<()> {
    let x509 = env.new_string("X.509")?;
    let factory = env
        .call_static_method(
            jni_str!("java/security/cert/CertificateFactory"),
            jni_str!("getInstance"),
            jni_sig!("(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;"),
            &[JValue::Object(x509.as_ref())],
        )?
        .l()?;
    let certificates = env.new_object_array(
        chain.len() as i32,
        jni_str!("java/security/cert/X509Certificate"),
        JObject::null(),
    )?;
    for (index, certificate) in chain.iter().enumerate() {
        if certificate.der.is_null() || !(1..=256 * 1024).contains(&certificate.length) {
            return Err(jni::errors::Error::WrongObjectType);
        }
        // SAFETY: The worker retains these buffers until the synchronous check returns.
        let der = unsafe { slice::from_raw_parts(certificate.der, certificate.length) };
        env.with_local_frame(6, |env| -> jni::errors::Result<()> {
            let bytes = env.byte_array_from_slice(der)?;
            let stream = env.new_object(
                jni_str!("java/io/ByteArrayInputStream"),
                jni_sig!("([B)V"),
                &[JValue::Object(bytes.as_ref())],
            )?;
            let certificate = env
                .call_method(
                    &factory,
                    jni_str!("generateCertificate"),
                    jni_sig!("(Ljava/io/InputStream;)Ljava/security/cert/Certificate;"),
                    &[JValue::Object(&stream)],
                )?
                .l()?;
            certificates.set_element(env, index, &certificate)
        })?;
    }
    let leaf = certificates.get_element(env, 0)?;
    let key = env
        .call_method(
            &leaf,
            jni_str!("getPublicKey"),
            jni_sig!("()Ljava/security/PublicKey;"),
            &[],
        )?
        .l()?;
    let algorithm = env
        .call_method(
            &key,
            jni_str!("getAlgorithm"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let algorithm = env.cast_local::<JString>(algorithm)?.try_to_string(env)?;
    let auth_type = env.new_string(if algorithm == "EC" {
        "ECDSA"
    } else {
        &algorithm
    })?;
    let verifier = default_verifier(env)?;
    let host = env.new_string(host)?;
    env.call_method(
        &verifier,
        jni_str!("checkServerTrusted"),
        jni_sig!("([Ljava/security/cert/X509Certificate;Ljava/lang/String;Ljava/lang/String;)Ljava/util/List;"),
        &[
            JValue::Object(certificates.as_ref()),
            JValue::Object(auth_type.as_ref()),
            JValue::Object(host.as_ref()),
        ],
    )?;
    Ok(())
}

fn default_verifier<'local>(env: &mut Env<'local>) -> jni::errors::Result<JObject<'local>> {
    let factory = jni_str!("javax/net/ssl/TrustManagerFactory");
    let algorithm = env
        .call_static_method(
            factory,
            jni_str!("getDefaultAlgorithm"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let factory = env
        .call_static_method(
            factory,
            jni_str!("getInstance"),
            jni_sig!("(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;"),
            &[JValue::Object(&algorithm)],
        )?
        .l()?;
    env.call_method(
        &factory,
        jni_str!("init"),
        jni_sig!("(Ljava/security/KeyStore;)V"),
        &[JValue::Object(&JObject::null())],
    )?;
    let managers = env
        .call_method(
            &factory,
            jni_str!("getTrustManagers"),
            jni_sig!("()[Ljavax/net/ssl/TrustManager;"),
            &[],
        )?
        .l()?;
    let managers = env.cast_local::<JObjectArray>(managers)?;
    for index in 0..managers.len(env)? {
        let manager = managers.get_element(env, index)?;
        if env.is_instance_of(&manager, jni_str!("javax/net/ssl/X509TrustManager"))? {
            return env.new_object(
                jni_str!("android/net/http/X509TrustManagerExtensions"),
                jni_sig!("(Ljavax/net/ssl/X509TrustManager;)V"),
                &[JValue::Object(&manager)],
            );
        }
    }
    Err(jni::errors::Error::WrongObjectType)
}
