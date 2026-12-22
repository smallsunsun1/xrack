//! Checked conversions for AOT host values. Nested models are copied at the
//! boundary. Failed decoding never publishes a partially updated UI value.
use crate::{Color, ColorScheme, Date, Length, Point2D, Point3D, Time, VecModel};
use js_sys::{Array, Object, Reflect, TypeError};
use wasm_bindgen::{JsCast, JsValue};

pub trait WebValue: Sized {
    fn decode(value: &JsValue) -> Result<Self, JsValue>;
    fn encode(&self) -> Result<JsValue, JsValue>;
}

pub fn invalid(message: &str) -> JsValue {
    TypeError::new(message).into()
}

pub fn record() -> JsValue {
    Object::new().into()
}

pub fn object(value: &JsValue) -> Result<(), JsValue> {
    if !value.is_object() || Array::is_array(value) {
        return Err(invalid("expected a record"));
    }
    Ok(())
}

pub fn field(value: &JsValue, key: &str) -> Result<JsValue, JsValue> {
    object(value)?;
    let name = JsValue::from_str(key);
    if !Object::has_own(value.unchecked_ref::<Object>(), &name) {
        return Err(invalid(&format!("missing field {key}")));
    }
    Reflect::get(value, &name)
}

pub fn read<T: WebValue>(value: &JsValue, key: &str) -> Result<T, JsValue> {
    T::decode(&field(value, key)?)
}

pub fn put(output: &JsValue, key: &str, value: &JsValue) -> Result<(), JsValue> {
    if Reflect::set(output, &JsValue::from_str(key), value)? {
        Ok(())
    } else {
        Err(invalid("cannot write record field"))
    }
}

pub fn write<T: WebValue>(output: &JsValue, key: &str, value: &T) -> Result<(), JsValue> {
    put(output, key, &value.encode()?)
}

pub fn tuple_field<T: WebValue>(input: &JsValue, index: u32, len: u32) -> Result<T, JsValue> {
    let values = field(input, "values")?
        .dyn_into::<Array>()
        .map_err(|_| invalid("expected tuple values"))?;
    if values.length() != len {
        return Err(invalid("wrong enum payload length"));
    }
    T::decode(&values.get(index))
}

pub fn array() -> Array {
    Array::new()
}

impl WebValue for String {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        value
            .as_string()
            .ok_or_else(|| invalid("expected a string"))
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok(JsValue::from_str(self))
    }
}

impl WebValue for bool {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        value.as_bool().ok_or_else(|| invalid("expected a boolean"))
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok((*self).into())
    }
}

impl WebValue for i64 {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        i64::try_from(value.clone()).map_err(|_| invalid("expected a signed 64-bit bigint"))
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok((*self).into())
    }
}

impl WebValue for f64 {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        value
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| invalid("expected a finite number"))
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok((*self).into())
    }
}

impl WebValue for Length {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        f64::decode(value).map(Self)
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        self.0.encode()
    }
}

fn integer(value: &JsValue) -> Result<i64, JsValue> {
    if !js_sys::Number::is_safe_integer(value) {
        return Err(invalid("expected a safe integer"));
    }
    Ok(f64::decode(value)? as i64)
}

impl WebValue for Color {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        u32::try_from(integer(value)?)
            .map(Self)
            .map_err(|_| invalid("expected a packed RGBA color"))
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok(self.0.into())
    }
}

impl WebValue for ColorScheme {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        match value.as_string().as_deref() {
            Some("system") => Ok(Self::System),
            Some("light") => Ok(Self::Light),
            Some("dark") => Ok(Self::Dark),
            _ => Err(invalid("expected system, light or dark")),
        }
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        Ok(match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
        .into())
    }
}

macro_rules! point {
    ($ty:ty, $($name:ident),+) => {
        impl WebValue for $ty {
            fn decode(value: &JsValue) -> Result<Self, JsValue> {
                Ok(Self { $($name: read(value, stringify!($name))?,)+ })
            }
            fn encode(&self) -> Result<JsValue, JsValue> {
                let output = record();
                $(write(&output,stringify!($name),&self.$name)?;)+
                Ok(output)
            }
        }
    }
}

point!(Point2D, x, y);
point!(Point3D, x, y, z);

macro_rules! civil_time {
    ($ty:ty, $($name:ident),+) => {
        impl WebValue for $ty {
            fn decode(value: &JsValue) -> Result<Self, JsValue> {
                Self::new($(integer(&field(value, stringify!($name))?)?),+)
                    .ok_or_else(|| invalid(concat!("invalid ",stringify!($ty))))
            }
            fn encode(&self) -> Result<JsValue, JsValue> {
                let output = record();
                $(write(&output,stringify!($name), &(self.$name as f64))?;)+
                Ok(output)
            }
        }
    }
}

civil_time!(Date, year, month, day);
civil_time!(Time, hour, minute, second);

impl<T: WebValue> WebValue for Vec<T> {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        let values = value
            .dyn_ref::<Array>()
            .ok_or_else(|| invalid("expected a list"))?;
        let mut output = Vec::new();
        for index in 0..values.length() {
            output.push(T::decode(&Reflect::get_u32(value, index)?)?);
        }
        Ok(output)
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        let output = array();
        for value in self {
            output.push(&value.encode()?);
        }
        Ok(output.into())
    }
}

impl<T: WebValue + Clone> WebValue for VecModel<T> {
    fn decode(value: &JsValue) -> Result<Self, JsValue> {
        Vec::decode(value).map(Self::from)
    }
    fn encode(&self) -> Result<JsValue, JsValue> {
        self.snapshot().encode()
    }
}
