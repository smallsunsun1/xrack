use super::intent::Intent;
use crate::android::directory::{
    application_cache_dir, close_resource, content_resolver, parse_uri, with_activity,
};
use android_activity::AndroidApp;
use jni::{
    Env, bind_java_type, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
};
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

bind_java_type! {
    MimeTypeMap => android.webkit.MimeTypeMap,
    methods {
        static fn get_singleton() -> MimeTypeMap,
        fn get_mime_type_from_extension(extension: JString) -> JString,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picker {
    Open { multiple: bool },
    InPlace { writable: bool },
    Directory { writable: bool },
    Create,
}

impl Picker {
    pub(super) fn intent<'local>(
        self,
        env: &mut Env<'local>,
        title: &str,
        extensions: &[String],
    ) -> jni::errors::Result<JObject<'local>> {
        const GRANT_READ_URI_PERMISSION: i32 = 0x01;
        const GRANT_WRITE_URI_PERMISSION: i32 = 0x02;
        const GRANT_PERSISTABLE_URI_PERMISSION: i32 = 0x40;
        let (action, flags) = match self {
            Self::Open { .. } => (
                "android.intent.action.OPEN_DOCUMENT",
                GRANT_READ_URI_PERMISSION,
            ),
            Self::InPlace { writable } => (
                "android.intent.action.OPEN_DOCUMENT",
                GRANT_READ_URI_PERMISSION
                    | GRANT_PERSISTABLE_URI_PERMISSION
                    | if writable {
                        GRANT_WRITE_URI_PERMISSION
                    } else {
                        0
                    },
            ),
            Self::Directory { writable } => (
                "android.intent.action.OPEN_DOCUMENT_TREE",
                GRANT_READ_URI_PERMISSION
                    | GRANT_PERSISTABLE_URI_PERMISSION
                    | if writable {
                        GRANT_WRITE_URI_PERMISSION
                    } else {
                        0
                    },
            ),
            Self::Create => (
                "android.intent.action.CREATE_DOCUMENT",
                GRANT_WRITE_URI_PERMISSION,
            ),
        };
        let action = env.new_string(action)?;
        let intent = Intent::new(env, &action)?;
        intent.add_flags(env, flags)?;
        if matches!(self, Self::Directory { .. }) {
            return Ok(intent.into());
        }

        let openable = env.new_string("android.intent.category.OPENABLE")?;
        intent.add_category(env, &openable)?;
        if !title.is_empty() {
            let key = env.new_string("android.intent.extra.TITLE")?;
            let title = env.new_string(title)?;
            intent.put_string(env, &key, &title)?;
        }
        if !matches!(self, Self::Create) {
            let multiple = matches!(self, Self::Open { multiple: true });
            let key = env.new_string("android.intent.extra.ALLOW_MULTIPLE")?;
            intent.put_boolean(env, &key, multiple)?;
            let types = mime_types(env, extensions)?;
            let mime = match types.as_slice() {
                [only] => only.as_str(),
                _ => "*/*",
            };
            let mime = env.new_string(mime)?;
            intent.set_type(env, &mime)?;
            if types.len() > 1 {
                let key = env.new_string("android.intent.extra.MIME_TYPES")?;
                let array = JObjectArray::<JString>::new(env, types.len(), JString::null())?;
                for (index, value) in types.iter().enumerate() {
                    let value = env.new_string(value)?;
                    array.set_element(env, index, &value)?;
                    env.delete_local_ref(value);
                }
                intent.put_strings(env, &key, &array)?;
            }
        } else {
            let extension = Path::new(title)
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .into_iter()
                .collect::<Vec<_>>();
            let types = mime_types(env, &extension)?;
            let mime = env.new_string(
                types
                    .first()
                    .map_or("application/octet-stream", String::as_str),
            )?;
            intent.set_type(env, &mime)?;
        }
        Ok(intent.into())
    }
}

fn mime_types(env: &mut Env<'_>, extensions: &[String]) -> jni::errors::Result<Vec<String>> {
    if extensions.is_empty() {
        return Ok(Vec::new());
    }
    let map = MimeTypeMap::get_singleton(env)?;
    let mut types = BTreeSet::new();
    for extension in extensions {
        let mime = env.with_local_frame(8, |env| {
            let extension = env.new_string(extension)?;
            let mime = map.get_mime_type_from_extension(env, &extension)?;
            if mime.is_null() {
                return Ok(None);
            }
            mime.try_to_string(env).map(Some)
        })?;
        let Some(mime) = mime else {
            // Keep unregistered extensions selectable. Import still checks the file name.
            return Ok(Vec::new());
        };
        types.insert(mime);
    }
    Ok(types.into_iter().collect())
}

pub(crate) struct ImportedFiles {
    directory: TempDir,
    pub(crate) paths: Vec<String>,
    folders: bool,
}

impl ImportedFiles {
    pub(crate) fn retain(self) -> Option<TempDir> {
        if self.folders {
            Some(self.directory)
        } else {
            let _ = self.directory.keep();
            None
        }
    }

    pub(super) fn into_media_selection(self) -> crate::media_selection::MediaSelection {
        let paths = self.paths.into_iter().map(PathBuf::from).collect();
        crate::media_selection::MediaSelection::new(self.directory.into(), paths)
    }
}

pub(super) fn selected_uris(
    env: &mut Env<'_>,
    intent: &JObject<'_>,
    accepts_clip_data: bool,
) -> jni::errors::Result<Vec<String>> {
    if accepts_clip_data {
        let clip = env
            .call_method(
                intent,
                jni_str!("getClipData"),
                jni_sig!("()Landroid/content/ClipData;"),
                &[],
            )?
            .l()?;
        if !clip.is_null() {
            let count = env
                .call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])?
                .i()?;
            let mut uris = Vec::new();
            for index in 0..count {
                let uri = env.with_local_frame(8, |env| {
                    let item = env
                        .call_method(
                            &clip,
                            jni_str!("getItemAt"),
                            jni_sig!("(I)Landroid/content/ClipData$Item;"),
                            &[JValue::Int(index)],
                        )?
                        .l()?;
                    let uri = env
                        .call_method(
                            &item,
                            jni_str!("getUri"),
                            jni_sig!("()Landroid/net/Uri;"),
                            &[],
                        )?
                        .l()?;
                    uri_string(env, &uri)
                })?;
                uris.extend(uri);
            }
            return Ok(uris);
        }
    }
    let uri = env
        .call_method(
            intent,
            jni_str!("getData"),
            jni_sig!("()Landroid/net/Uri;"),
            &[],
        )?
        .l()?;
    Ok(uri_string(env, &uri)?.into_iter().collect())
}

fn uri_string(env: &mut Env<'_>, uri: &JObject<'_>) -> jni::errors::Result<Option<String>> {
    if uri.is_null() {
        return Ok(None);
    }
    let value = env
        .call_method(
            uri,
            jni_str!("toString"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    env.cast_local::<JString>(value)?
        .try_to_string(env)
        .map(Some)
}

pub(super) fn import_files(
    app: &AndroidApp,
    uris: Vec<String>,
    extensions: &[String],
) -> Result<ImportedFiles, String> {
    import_files_with_budget(app, uris, extensions, None)
}

pub(super) fn import_files_with_budget(
    app: &AndroidApp,
    uris: Vec<String>,
    extensions: &[String],
    mut remaining: Option<u64>,
) -> Result<ImportedFiles, String> {
    let cache = application_cache_dir(app)?;
    let directory = tempfile::Builder::new()
        .prefix("xrack-file-")
        .tempdir_in(cache)
        .map_err(|error| error.to_string())?;
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for location in uris {
        if !seen.insert(location.clone()) {
            continue;
        }
        let name = with_activity(app, |env, activity| {
            let uri = parse_uri(env, &location)?;
            let resolver = content_resolver(env, activity)?;
            display_name(env, &resolver, &uri)
        })?;
        let name = name
            .filter(|name| !matches!(name.as_str(), "" | "." | ".."))
            .unwrap_or_else(|| "document".into())
            .replace(['/', '\\', '\0'], "_");
        let lower = name.to_lowercase();
        if !extensions.is_empty()
            && !extensions.iter().any(|extension| {
                lower
                    .strip_suffix(extension)
                    .is_some_and(|prefix| prefix.ends_with('.'))
            })
        {
            return Err("The selected document does not match the requested file types.".into());
        }
        // Each file keeps its display name, even when two providers return the same one.
        let subdirectory = directory.path().join(paths.len().to_string());
        std::fs::create_dir(&subdirectory).map_err(|error| error.to_string())?;
        let path = subdirectory
            .join(name)
            .into_os_string()
            .into_string()
            .map_err(|_| "The document cache path cannot be represented as UTF-8.")?;
        let copied = with_activity(app, |env, activity| {
            let uri = parse_uri(env, &location)?;
            let resolver = content_resolver(env, activity)?;
            let target = java_path(env, &path)?;
            let destination = env.new_string(&path)?;
            let options =
                env.new_object_array(0, jni_str!("java/nio/file/CopyOption"), JObject::null())?;
            let input = env
                .call_method(
                    &resolver,
                    jni_str!("openInputStream"),
                    jni_sig!("(Landroid/net/Uri;)Ljava/io/InputStream;"),
                    &[JValue::Object(&uri)],
                )?
                .l()?;
            if input.is_null() {
                return Err(jni::errors::Error::NullPtr(
                    "ContentResolver.openInputStream",
                ));
            }
            let copy = if let Some(bytes) = remaining {
                env.call_method(
                    activity,
                    jni_str!("copyXrackDocumentStream"),
                    jni_sig!("(Ljava/io/InputStream;Ljava/lang/String;J)J"),
                    &[
                        JValue::Object(&input),
                        JValue::Object(destination.as_ref()),
                        JValue::Long(bytes as i64),
                    ],
                )
            } else {
                env.call_static_method(
                    jni_str!("java/nio/file/Files"),
                    jni_str!("copy"),
                    jni_sig!(
                        "(Ljava/io/InputStream;Ljava/nio/file/Path;[Ljava/nio/file/CopyOption;)J"
                    ),
                    &[
                        JValue::Object(&input),
                        JValue::Object(&target),
                        JValue::Object(options.as_ref()),
                    ],
                )
            };
            let (copy, close) = close_resource(env, &input, copy);
            let copied = copy?.j()?;
            close?;
            Ok(copied)
        })?;
        if let Some(remaining) = &mut remaining {
            *remaining = remaining
                .checked_sub(copied as u64)
                .ok_or("The media selection exceeds the requested byte limit.")?;
        }
        paths.push(path);
    }
    Ok(ImportedFiles {
        directory,
        paths,
        folders: false,
    })
}

pub(super) fn import_folders(app: &AndroidApp, uris: &[String]) -> Result<ImportedFiles, String> {
    let directory = tempfile::Builder::new()
        .prefix("xrack-folder-")
        .tempdir_in(application_cache_dir(app)?)
        .map_err(|error| error.to_string())?;
    let path = directory
        .path()
        .to_str()
        .ok_or("The folder cache path cannot be represented as UTF-8.")?;
    let paths = with_activity(app, |env, activity| {
        let sources = JObjectArray::<JString>::new(env, uris.len(), JString::null())?;
        for (index, uri) in uris.iter().enumerate() {
            let uri = env.new_string(uri)?;
            sources.set_element(env, index, &uri)?;
            env.delete_local_ref(uri);
        }
        let destination = env.new_string(path)?;
        let result = env
            .call_method(
                activity,
                jni_str!("copyXrackFolders"),
                jni_sig!("([Ljava/lang/String;Ljava/lang/String;)[Ljava/lang/String;"),
                &[
                    JValue::Object(sources.as_ref()),
                    JValue::Object(destination.as_ref()),
                ],
            )?
            .l()?;
        let result = env.cast_local::<JObjectArray<JString>>(result)?;
        let mut paths = Vec::new();
        for index in 0..result.len(env)? {
            let path = result.get_element(env, index)?;
            paths.push(path.try_to_string(env)?);
            env.delete_local_ref(path);
        }
        Ok(paths)
    })?;
    Ok(ImportedFiles {
        directory,
        paths,
        folders: true,
    })
}

pub(super) fn export_file(app: &AndroidApp, source: &str, destination: &str) -> Result<(), String> {
    let result = with_activity(app, |env, activity| {
        let uri = parse_uri(env, destination)?;
        let resolver = content_resolver(env, activity)?;
        write_document(env, &resolver, &uri, source)
    });
    if result.is_err() {
        discard_export(app, destination);
    }
    result
}

/// The destination is a new document returned by ACTION_CREATE_DOCUMENT.
pub(super) fn discard_export(app: &AndroidApp, destination: &str) {
    let _ = with_activity(app, |env, activity| {
        let uri = parse_uri(env, destination)?;
        let resolver = content_resolver(env, activity)?;
        env.call_static_method(
            jni_str!("android/provider/DocumentsContract"),
            jni_str!("deleteDocument"),
            jni_sig!("(Landroid/content/ContentResolver;Landroid/net/Uri;)Z"),
            &[JValue::Object(&resolver), JValue::Object(&uri)],
        )?;
        Ok(())
    });
}

pub(super) fn export_files(
    app: &AndroidApp,
    sources: Vec<PathBuf>,
    tree: String,
) -> Result<(), String> {
    let paths = sources
        .iter()
        .map(|path| {
            let source = super::export_source(path)?;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("The export source has no file name.")?;
            Ok((source, name))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let entries = crate::AndroidDirectory::new(app.clone(), tree.clone()).entries()?;
    let mut names = entries
        .iter()
        .map(|entry| entry.name().to_owned())
        .collect();
    let total = paths.len();
    for (saved, (source, filename)) in paths.into_iter().enumerate() {
        let name = available_name(&mut names, filename);
        let extension = Path::new(filename)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .into_iter()
            .collect::<Vec<_>>();
        with_activity(app, |env, activity| {
            let resolver = content_resolver(env, activity)?;
            let tree = parse_uri(env, &tree)?;
            let contract = env.find_class(jni_str!("android/provider/DocumentsContract"))?;
            let types = mime_types(env, &extension)?;
            let mime = types
                .first()
                .map_or("application/octet-stream", String::as_str);
            let uri = create_document(env, &contract, &resolver, &tree, mime, &name)?;
            let copy = write_document(env, &resolver, &uri, source);
            if let Err(error) = env.exception_catch().and(copy) {
                // Only remove the incomplete document created by this request.
                let _ = env.call_static_method(
                    &contract,
                    jni_str!("deleteDocument"),
                    jni_sig!("(Landroid/content/ContentResolver;Landroid/net/Uri;)Z"),
                    &[JValue::Object(&resolver), JValue::Object(&uri)],
                );
                let _ = env.exception_catch();
                return Err(error);
            }
            Ok(())
        })
        .map_err(|error| {
            format!("Saved {saved} of {total} files. Cannot export {filename}: {error}")
        })?;
    }
    Ok(())
}

fn create_document<'local>(
    env: &mut Env<'local>,
    contract: &jni::objects::JClass<'_>,
    resolver: &JObject<'_>,
    tree: &JObject<'_>,
    mime: &str,
    name: &str,
) -> jni::errors::Result<JObject<'local>> {
    let id = env
        .call_static_method(
            contract,
            jni_str!("getTreeDocumentId"),
            jni_sig!("(Landroid/net/Uri;)Ljava/lang/String;"),
            &[JValue::Object(tree)],
        )?
        .l()?;
    let directory = env
        .call_static_method(
            contract,
            jni_str!("buildDocumentUriUsingTree"),
            jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;"),
            &[JValue::Object(tree), JValue::Object(&id)],
        )?
        .l()?;
    let mime = env.new_string(mime)?;
    let name = env.new_string(name)?;
    let uri = env.call_static_method(
        contract,
        jni_str!("createDocument"),
        jni_sig!("(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;"),
        &[
            JValue::Object(resolver),
            JValue::Object(&directory),
            JValue::Object(mime.as_ref()),
            JValue::Object(name.as_ref()),
        ],
    )?.l()?;
    if uri.is_null() {
        return Err(jni::errors::Error::NullPtr(
            "DocumentsContract.createDocument",
        ));
    }
    Ok(uri)
}

fn available_name(used: &mut HashSet<String>, filename: &str) -> String {
    let mut name = filename.to_owned();
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(filename);
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| format!(".{value}"))
        .unwrap_or_default();
    let mut suffix = 2;
    while !used.insert(name.clone()) {
        name = format!("{stem} ({suffix}){extension}");
        suffix += 1;
    }
    name
}

fn write_document(
    env: &mut Env<'_>,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
    source: &str,
) -> jni::errors::Result<()> {
    let source = java_path(env, source)?;
    let mode = env.new_string("wt")?;
    let output = env
        .call_method(
            resolver,
            jni_str!("openOutputStream"),
            jni_sig!("(Landroid/net/Uri;Ljava/lang/String;)Ljava/io/OutputStream;"),
            &[JValue::Object(uri), JValue::Object(mode.as_ref())],
        )?
        .l()?;
    if output.is_null() {
        return Err(jni::errors::Error::NullPtr(
            "ContentResolver.openOutputStream",
        ));
    }
    let copy = env.call_static_method(
        jni_str!("java/nio/file/Files"),
        jni_str!("copy"),
        jni_sig!("(Ljava/nio/file/Path;Ljava/io/OutputStream;)J"),
        &[JValue::Object(&source), JValue::Object(&output)],
    );
    let (copy, close) = close_resource(env, &output, copy);
    copy?;
    close
}

fn display_name(
    env: &mut Env<'_>,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
) -> jni::errors::Result<Option<String>> {
    let name = env.new_string("_display_name")?;
    let projection = env.new_object_array(1, jni_str!("java/lang/String"), &name)?;
    let null = JObject::null();
    let cursor = env.call_method(
        resolver,
        jni_str!("query"),
        jni_sig!("(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;"),
        &[
            JValue::Object(uri),
            JValue::Object(projection.as_ref()),
            JValue::Object(&null),
            JValue::Object(&null),
            JValue::Object(&null),
        ],
    )?.l()?;
    if cursor.is_null() {
        return Ok(None);
    }
    let read = (|| {
        if !env
            .call_method(&cursor, jni_str!("moveToFirst"), jni_sig!("()Z"), &[])?
            .z()?
        {
            return Ok(None);
        }
        let value = env
            .call_method(
                &cursor,
                jni_str!("getString"),
                jni_sig!("(I)Ljava/lang/String;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        env.cast_local::<JString>(value)?
            .try_to_string(env)
            .map(Some)
    })();
    let (read, close) = close_resource(env, &cursor, read);
    let name = read?;
    close?;
    Ok(name)
}

fn java_path<'local>(env: &mut Env<'local>, path: &str) -> jni::errors::Result<JObject<'local>> {
    let path = env.new_string(path)?;
    let file = env.new_object(
        jni_str!("java/io/File"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[JValue::Object(path.as_ref())],
    )?;
    env.call_method(
        &file,
        jni_str!("toPath"),
        jni_sig!("()Ljava/nio/file/Path;"),
        &[],
    )?
    .l()
}
