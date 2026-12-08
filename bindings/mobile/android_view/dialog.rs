use super::{jni_result, with_view};
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
    sys::{jboolean, jobject},
};
use xrack_runtime::{
    FileDialogMode, MessageButtons, NativeDialogOptions, NativeDialogResult, StandardButtonKind,
};

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeTakeDialog<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
) -> jobject {
    env.with_env(|env| -> jni::errors::Result<jobject> {
        let request = jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .and_then(|view| view.input().begin_native_dialog()))
            }),
        )?;
        let Some(request) = request else {
            return Ok(std::ptr::null_mut());
        };
        let (mode, title, text, directory, extensions, export_source, export_name) = match request.options.as_ref() {
            NativeDialogOptions::File(options) => match options.export_request().and_then(|export| {
                if export.is_some() { Ok((export, Vec::new())) } else { options.filters().map(|filters| (None, filters)) }
            }) {
                Ok((Some((_source, name)), _)) => (9, options.title.as_str(), String::new(), options.directory.as_str(), Vec::new(), options.export_source.as_str(), name),
                Ok((None, filters)) => {
                    let mode = match options.mode {
                        FileDialogMode::OpenFile => 0,
                        FileDialogMode::OpenFiles => 1,
                        FileDialogMode::SelectFolder => 2,
                        FileDialogMode::SelectFolders => 3,
                        FileDialogMode::SaveFile => 4,
                    };
                    (
                        mode,
                        options.title.as_str(),
                        String::new(),
                        options.directory.as_str(),
                        filters
                            .into_iter()
                            .flat_map(|(_, types)| types)
                            .collect::<Vec<_>>(),
                        "", "",
                    )
                }
                Err(error) => (4, "", error.to_owned(), "", Vec::new(), "", ""),
            },
            NativeDialogOptions::Message(options) => {
                let mode = match options.buttons {
                    MessageButtons::Ok => 5,
                    MessageButtons::OkCancel => 6,
                    MessageButtons::YesNo => 7,
                    MessageButtons::YesNoCancel => 8,
                };
                let message = [options.text.as_str(), options.informative_text.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                (mode, options.title.as_str(), message, "", Vec::new(), "", "")
            }
        };
        let title = env.new_string(title)?;
        let text = env.new_string(text)?;
        let directory = env.new_string(directory)?;
        let export_source = env.new_string(export_source)?;
        let export_name = env.new_string(export_name)?;
        let types = JObjectArray::<JString>::new(env, extensions.len(), JString::null())?;
        for (index, extension) in extensions.into_iter().enumerate() {
            let value = env.new_string(extension)?;
            types.set_element(env, index, &value)?;
            env.delete_local_ref(value);
        }
        Ok(env
            .new_object(
                jni_str!("dev/xrack/platform/XRackDialogRequest"),
                jni_sig!(
                    "(JILjava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"
                ),
                &[
                    JValue::Long(request.id as i64),
                    JValue::Int(mode),
                    JValue::Object(title.as_ref()),
                    JValue::Object(text.as_ref()),
                    JValue::Object(directory.as_ref()),
                    JValue::Object(types.as_ref()),
                    JValue::Object(export_source.as_ref()),
                    JValue::Object(export_name.as_ref()),
                ],
            )?
            .into_raw())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeDialogIsCurrent(
    mut env: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    id: i64,
) -> jboolean {
    env.with_env(|env| {
        jni_result(
            env,
            with_view(token, |_, view| {
                Ok(view
                    .as_mut()
                    .is_some_and(|view| view.input().native_dialog_is_current(id as u64)))
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_xrack_platform_XRackSurfaceView_nativeFinishDialog<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    id: i64,
    code: i32,
    files: JObjectArray<'local, JString<'local>>,
    error: JString<'local>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<bool> {
        let result = match code {
            -2 => NativeDialogResult::Abandoned,
            -1 => NativeDialogResult::Failed(error.try_to_string(env)?),
            0 => NativeDialogResult::Canceled,
            1 => NativeDialogResult::Files(
                (0..files.len(env)?)
                    .map(|index| {
                        env.with_local_frame(4, |env| {
                            files.get_element(env, index)?.try_to_string(env)
                        })
                    })
                    .collect::<jni::errors::Result<Vec<_>>>()?,
            ),
            2 => NativeDialogResult::Button(StandardButtonKind::Ok),
            3 => NativeDialogResult::Button(StandardButtonKind::Yes),
            4 => NativeDialogResult::Button(StandardButtonKind::No),
            5 => NativeDialogResult::Button(StandardButtonKind::Cancel),
            6 => NativeDialogResult::Exported,
            _ => NativeDialogResult::Failed("The dialog returned an unknown result.".into()),
        };
        jni_result(
            env,
            with_view(token, |_, view| {
                let Some(view) = view else { return Ok(false) };
                let input = view.input();
                let current = input.native_dialog_is_current(id as u64);
                Ok(input.finish_native_dialog(id as u64, result) && current)
            }),
        )
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}
