use super::directory::with_activity;
use crate::credentials::Operation;
use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JByteArray, JObject, JValue},
};

pub(crate) fn perform(
    app: &AndroidApp,
    name: &str,
    operation: Operation,
) -> Result<Option<Vec<u8>>, String> {
    with_activity(app, |env, activity| {
        let name = env.new_string(name)?;
        let null = JObject::null();
        let bytes = match &operation {
            Operation::Write(value) => Some(env.byte_array_from_slice(value)?),
            _ => None,
        };
        let opcode = match operation {
            Operation::Read => 0,
            Operation::Write(_) => 1,
            Operation::Remove => 2,
        };
        let answer = env
            .call_method(
                activity,
                jni_str!("accessXrackCredentials"),
                jni_sig!("(ILjava/lang/String;[B)[B"),
                &[
                    JValue::Int(opcode),
                    JValue::Object(name.as_ref()),
                    JValue::Object(bytes.as_ref().map_or(&null, AsRef::as_ref)),
                ],
            )?
            .l()?;
        if answer.is_null() {
            return Ok(None);
        }
        let array = env.cast_local::<JByteArray>(answer)?;
        env.convert_byte_array(&array).map(Some)
    })
}
