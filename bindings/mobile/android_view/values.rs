//! Conversion between Java host objects and interpreter values.

use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
};
use std::collections::BTreeMap;
use xrack_runtime::{Color, Date, Length, RecordValue, Time, Value};

pub(super) fn to_java<'local>(
    env: &mut Env<'local>,
    value: &Value,
) -> jni::errors::Result<JObject<'local>> {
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
        Value::Point2D(p) => env.new_object(
            jni_str!("dev/xrack/platform/XRackPoint2D"),
            jni_sig!("(DD)V"),
            &[JValue::Double(p.x.0), JValue::Double(p.y.0)],
        ),
        Value::Point3D(p) => env.new_object(
            jni_str!("dev/xrack/platform/XRackPoint3D"),
            jni_sig!("(DDD)V"),
            &[
                JValue::Double(p.x),
                JValue::Double(p.y),
                JValue::Double(p.z),
            ],
        ),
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
        Value::ColorScheme(scheme) => env.new_object(
            jni_str!("dev/xrack/platform/XRackNativeColorScheme"),
            jni_sig!("(I)V"),
            &[JValue::Int(xrack_host::color_scheme_tag(*scheme))],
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
        Value::DateList(values) => java_list(
            env,
            "Date",
            values.iter().copied().map(Value::Date).collect(),
        ),
        Value::DateModel(values) => java_list(
            env,
            "Date",
            values.snapshot().into_iter().map(Value::Date).collect(),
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

pub(super) fn to_java_array<'local>(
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

pub(super) fn from_java_array(
    env: &mut Env<'_>,
    array: &JObjectArray<'_>,
) -> jni::errors::Result<Vec<Value>> {
    (0..array.len(env)?)
        .map(|index| {
            env.with_local_frame(16, |env| {
                let value = array.get_element(env, index)?;
                from_java(env, value)
            })
        })
        .collect()
}

pub(super) fn from_java(env: &mut Env<'_>, value: JObject<'_>) -> jni::errors::Result<Value> {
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
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackPoint2D"))? {
        let x = env
            .call_method(&value, jni_str!("getX"), jni_sig!("()D"), &[])?
            .d()?;
        let y = env
            .call_method(&value, jni_str!("getY"), jni_sig!("()D"), &[])?
            .d()?;
        return Ok(Value::Point2D(xrack_runtime::Point2D::new(
            Length(x),
            Length(y),
        )));
    }
    if env.is_instance_of(&value, jni_str!("dev/xrack/platform/XRackPoint3D"))? {
        let x = env
            .call_method(&value, jni_str!("getX"), jni_sig!("()D"), &[])?
            .d()?;
        let y = env
            .call_method(&value, jni_str!("getY"), jni_sig!("()D"), &[])?
            .d()?;
        let z = env
            .call_method(&value, jni_str!("getZ"), jni_sig!("()D"), &[])?
            .d()?;
        return Ok(Value::Point3D(xrack_runtime::Point3D::new(x, y, z)));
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
    if env.is_instance_of(
        &value,
        jni_str!("dev/xrack/platform/XRackNativeColorScheme"),
    )? {
        let tag = env
            .call_method(&value, jni_str!("getCode"), jni_sig!("()I"), &[])?
            .i()?;
        return xrack_host::color_scheme(tag)
            .map(Value::ColorScheme)
            .map_err(|_| jni::errors::Error::WrongObjectType);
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
        return xrack_host::typed_list(&name, items)
            .map_err(|_| jni::errors::Error::WrongObjectType);
    }
    Err(jni::errors::Error::WrongObjectType)
}
