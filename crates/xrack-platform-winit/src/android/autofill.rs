use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JValue},
};
use xrack_layout::AutofillField;
use xrack_runtime::InputType;

/// Encode a window's native autofill snapshot for either Android host view.
#[doc(hidden)]
pub fn fields_to_java<'local>(
    env: &mut Env<'local>,
    fields: &[AutofillField],
) -> jni::errors::Result<JObjectArray<'local>> {
    let length = i32::try_from(fields.len()).map_err(|_| jni::errors::Error::WrongObjectType)?;
    let class = jni_str!("dev/xrack/platform/XRackAutofillField");
    let array = env.new_object_array(length, class, JObject::null())?;
    for (index, field) in fields.iter().enumerate() {
        env.with_local_frame(8, |env| {
            let text = env.new_string(&field.value)?;
            let item = env.new_object(
                class,
                jni_sig!("(IIIZFFFFLjava/lang/String;)V"),
                &[
                    JValue::Int(field.id),
                    JValue::Int(field.kind as i32),
                    JValue::Int(keyboard_code(field.input_type)),
                    JValue::Bool(field.focused),
                    JValue::Float(field.bounds.x),
                    JValue::Float(field.bounds.y),
                    JValue::Float(field.bounds.width),
                    JValue::Float(field.bounds.height),
                    JValue::Object(text.as_ref()),
                ],
            )?;
            array.set_element(env, index, &item)
        })?;
    }
    Ok(array)
}

fn keyboard_code(input: InputType) -> i32 {
    match input {
        InputType::Text => 0,
        InputType::Password => 1,
        InputType::Number => 2,
        InputType::Decimal => 3,
        InputType::Search => 4,
        InputType::Email => 5,
        InputType::Url => 6,
        InputType::Tel => 7,
    }
}
