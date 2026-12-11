use crate::{BarcodeFormat, DecodedBarcode, android::directory::with_activity};
use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JObjectArray, JString, JValue},
};
use std::path::Path;

pub(crate) fn read(app: &AndroidApp, path: &Path) -> Result<Vec<DecodedBarcode>, String> {
    let path = path.to_str().ok_or("The image path is not UTF-8.")?;
    let fields = with_activity(app, |env, activity| {
        let path = env.new_string(path)?;
        let values = env
            .call_method(
                activity,
                jni_str!("decodeXrackBarcodes"),
                jni_sig!("(Ljava/lang/String;)[Ljava/lang/String;"),
                &[JValue::Object(path.as_ref())],
            )?
            .l()?;
        let values = env.cast_local::<JObjectArray<JString>>(values)?;
        (0..values.len(env)?)
            .map(|index| {
                let string = values.get_element(env, index)?;
                let text = string.try_to_string(env)?;
                env.delete_local_ref(string);
                Ok(text)
            })
            .collect::<jni::errors::Result<Vec<_>>>()
    })?;
    let mut fields = fields.into_iter();
    let mut codes = Vec::with_capacity(fields.len() / 2);
    while let Some(format) = fields.next() {
        let format = BarcodeFormat::from_wire(&format)
            .ok_or("Android returned an unknown barcode format.")?;
        let text = fields
            .next()
            .ok_or("Android returned an incomplete barcode.")?;
        codes.push(DecodedBarcode { format, text });
    }
    Ok(codes)
}
