use crate::{EmbeddedAppearance, UserEvent, desktop::WindowEvents, text_indices::byte_offset};
use android_activity::AndroidApp;
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str,
    objects::{JFloatArray, JIntArray, JObject, JObjectArray, JString, JValue},
    refs::Global,
    strings::JNIStr,
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use xrack_layout::{
    AutofillField, AutofillForm, AutofillKind, FontScale, Interaction, LayoutNode, Target,
};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    ColorScheme, InputPurpose, InputType, LayoutDirection, Node, ReturnKey, is_multiline_text_input,
};

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static EDITORS: LazyLock<Mutex<HashMap<i64, WindowEvents>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct Edit {
    token: i64,
    epoch: i64,
    serial: i64,
    pub kind: i32,
    pub value: String,
    pub preedit: String,
    pub selection: Range<usize>,
    pub anchor: Range<usize>,
}

impl Edit {
    pub(crate) fn align_preedit(&mut self) {
        let range = crate::text_indices::cover_graphemes(&self.value, self.anchor.clone());
        if range == self.anchor {
            return;
        }
        let (Some(prefix), Some(suffix)) = (
            self.value.get(range.start..self.anchor.start),
            self.value.get(self.anchor.end..range.end),
        ) else {
            return;
        };
        // Android can compose one scalar of an existing grapheme. Keep its
        // untouched neighbors while replacing the complete grapheme in XRack.
        let mut preedit = String::with_capacity(prefix.len() + self.preedit.len() + suffix.len());
        preedit.push_str(prefix);
        preedit.push_str(&self.preedit);
        preedit.push_str(suffix);
        self.selection = self.selection.start + prefix.len()..self.selection.end + prefix.len();
        self.anchor = range;
        self.preedit = preedit;
    }
}

pub(crate) struct TextInput {
    app: AndroidApp,
    token: i64,
    epoch: i64,
    serial: i64,
    focused: Option<Target>,
    observed: String,
    mode: (i32, i32),
    sensitive: bool,
    assistance: u8,
    autofill: AutofillForm,
    published_autofill: Vec<AutofillField>,
    published_cursor: Option<(i64, i64, [f32; 3])>,
    composing: bool,
    applying: bool,
    keyboard_requested: bool,
    pub(crate) uses_system_back: bool,
    back_mode: i32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WindowInsets {
    pub ime_top: Option<u32>,
    pub bars: Option<[u32; 4]>,
}

impl TextInput {
    pub fn new(app: AndroidApp, events: WindowEvents) -> Result<Self, String> {
        // SAFETY: AndroidApp retains its VM and global Activity reference.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let raw = app.activity_as_ptr().cast();
        vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
            // SAFETY: Borrow the reference for this JNI frame without taking ownership.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            let class = env.get_object_class(&activity)?;
            // SAFETY: edit_text has the instance JNI ABI and parameters declared here.
            let method = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("editText"),
                    jni_str!("(JJJILjava/lang/String;Ljava/lang/String;IIII)V"),
                    edit_text as *mut std::ffi::c_void,
                )
            };
            // SAFETY: autofill_text matches XRackActivity's instance JNI descriptor.
            let fill = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("autofillText"),
                    jni_str!("(J[I[Ljava/lang/String;)V"),
                    autofill_text as *mut std::ffi::c_void,
                )
            };
            // SAFETY: window_insets matches XRackActivity's instance JNI descriptor.
            let geometry = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("windowInsets"),
                    jni_str!("(JIIIII)V"),
                    window_insets as *mut std::ffi::c_void,
                )
            };
            // SAFETY: system_back matches XRackActivity's instance JNI descriptor.
            let back = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("systemBackGesture"),
                    jni_str!("(JIF)V"),
                    system_back as *mut std::ffi::c_void,
                )
            };
            // SAFETY: system_appearance matches XRackActivity's instance JNI descriptor.
            let appearance = unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("systemAppearance"),
                    jni_str!("(JF[FZZZZZ)V"),
                    system_appearance as *mut std::ffi::c_void,
                )
            };
            // SAFETY: XRackActivity declares these native methods with the descriptors above.
            unsafe {
                env.register_native_methods(&class, &[method, fill, geometry, back, appearance])?;
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?;
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        EDITORS
            .lock()
            .map_err(|error| error.to_string())?
            .insert(token, events);
        let mut input = Self {
            app,
            token,
            epoch: 0,
            serial: 0,
            focused: None,
            observed: String::new(),
            mode: (0, 0),
            sensitive: false,
            assistance: 0,
            autofill: AutofillForm::default(),
            published_autofill: Vec::new(),
            published_cursor: None,
            composing: false,
            applying: false,
            keyboard_requested: false,
            uses_system_back: false,
            back_mode: 0,
        };
        input.uses_system_back =
            crate::android::directory::with_activity(&input.app, |env, activity| {
                env.call_method(
                    activity,
                    jni_str!("mountSystemEvents"),
                    jni_sig!("(J)Z"),
                    &[JValue::Long(token)],
                )?
                .z()
            })?;
        Ok(input)
    }

    pub(crate) fn finish_system_back(&self) -> Result<(), String> {
        self.call_system_method(jni_str!("finishSystemBack"))
    }

    pub(crate) fn update_system_back(&mut self, mode: i32) -> Result<(), String> {
        if mode == self.back_mode {
            return Ok(());
        }
        crate::android::directory::with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("syncSystemBack"),
                jni_sig!("(JI)V"),
                &[JValue::Long(self.token), JValue::Int(mode)],
            )?;
            Ok(())
        })?;
        self.back_mode = mode;
        Ok(())
    }

    fn call_system_method(&self, method: &JNIStr) -> Result<(), String> {
        // SAFETY: AndroidApp retains its VM and global Activity reference.
        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr().cast()) };
        let raw = self.app.activity_as_ptr().cast();
        vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
            // SAFETY: The Activity reference is borrowed for this JNI frame.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            env.call_method(
                activity,
                method,
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?;
            Ok(())
        })
        .map_err(|error| error.to_string())
    }

    pub fn focus(
        &mut self,
        target: &Target,
        node: &Node,
        keyboard: (ReturnKey, Option<[bool; 2]>),
        value: &str,
        selection: Range<usize>,
        composing: bool,
    ) -> bool {
        let different_field = self.focused.as_ref() != Some(target);
        // Do not retire the input connection while the IME is composing text.
        let defer_traits = !different_field && (self.composing || composing || self.applying);
        let mode = if defer_traits {
            self.mode
        } else {
            input_mode(node, keyboard)
        };
        let sensitive = node.is_password()
            || matches!(
                node.input_purpose(),
                InputPurpose::CurrentPassword
                    | InputPurpose::NewPassword
                    | InputPurpose::OneTimeCode
            );
        let reopen_keyboard = different_field || self.keyboard_requested;
        let assistance = if !defer_traits {
            node.keyboard_assistance().native_code()
        } else {
            self.assistance
        };
        let changed = different_field
            || self.keyboard_requested
            || self.mode != mode
            || self.sensitive != sensitive
            || self.assistance != assistance
            || self.observed != value
            || (self.composing && !composing && !self.applying);
        if changed {
            self.keyboard_requested = false;
            self.epoch += 1;
            self.serial = 0;
            self.composing = false;
            self.focused = Some(target.clone());
            self.observed = value.into();
            self.mode = mode;
            self.sensitive = sensitive;
            self.assistance = assistance;
        }
        if self.applying || self.composing {
            return true;
        }
        self.sync(value, selection, true, reopen_keyboard).is_ok()
    }

    // Android can briefly drop window focus while rotating a live Activity.
    // Keep the same settled editor served so the IME retains its visibility
    // (including a deliberate dismissal). Compositions still need cancellation.
    pub fn retains_editor(&self, target: &Target) -> bool {
        !self.composing && self.focused.as_ref() == Some(target)
    }

    pub fn clear_focus(&mut self) {
        self.keyboard_requested = false;
        if self.focused.take().is_some() {
            self.epoch += 1;
            self.serial = 0;
            self.composing = false;
            let _ = self.sync("", 0..0, false, false);
        }
    }

    pub fn place_cursor(&mut self, caret: Option<xrack_layout::Rect>, scale: f64) {
        if self.focused.is_none() {
            return;
        }
        let scale = scale as f32;
        let bounds = caret.map_or([0.0; 3], |rect| {
            [rect.x * scale, rect.y * scale, rect.height * scale]
        });
        let update = (self.epoch, self.serial, bounds);
        if self.published_cursor == Some(update) {
            return;
        }
        // A composing edit does not replace the editable buffer on Android.
        // Deliver geometry independently so the candidate UI can still move.
        let [x, top, height] = bounds;
        if super::directory::with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("placeTextCursor"),
                jni_sig!("(JJJFFF)V"),
                &[
                    JValue::Long(self.token),
                    JValue::Long(self.epoch),
                    JValue::Long(self.serial),
                    JValue::Float(x),
                    JValue::Float(top),
                    JValue::Float(height),
                ],
            )?;
            Ok(())
        })
        .is_ok()
        {
            self.published_cursor = Some(update);
        }
    }

    pub fn request_keyboard(&mut self) {
        self.keyboard_requested = true;
    }

    pub fn dismiss_keyboard_for_scroll(&self, target: &Target) {
        if self.focused.as_ref() == Some(target) && !self.composing && !self.applying {
            let _ = self.call_system_method(jni_str!("dismissKeyboardForScroll"));
        }
    }

    pub fn sync_autofill(&mut self, input: &Interaction, scene: &Node, layout: &LayoutNode) {
        let eligible = input
            .focused
            .as_ref()
            .and_then(|target| target.node_in(scene))
            .is_some_and(|node| !node.text_read_only() && AutofillKind::for_node(node).is_some());
        if !eligible && self.published_autofill.is_empty() {
            return;
        }
        // SAFETY: AndroidApp retains the VM and Activity for this call.
        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr().cast()) };
        let raw = self.app.activity_as_ptr().cast();
        let _ = vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
            // SAFETY: The Activity is borrowed for this JNI frame.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            let enabled = env
                .call_method(&activity, jni_str!("autofillEnabled"), jni_sig!("()Z"), &[])?
                .z()?;
            let fields = if enabled {
                self.autofill.fields(input, scene, layout)
            } else {
                Vec::new()
            };
            if fields != self.published_autofill {
                let array = super::autofill::fields_to_java(env, &fields)?;
                env.call_method(
                    activity,
                    jni_str!("syncAutofill"),
                    jni_sig!("(J[Ldev/xrack/platform/XRackAutofillField;)V"),
                    &[JValue::Long(self.token), JValue::Object(array.as_ref())],
                )?;
                self.published_autofill = fields;
            }
            Ok(())
        });
    }

    pub fn autofill_target(
        &mut self,
        id: i32,
        input: &Interaction,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<Target> {
        self.published_autofill
            .iter()
            .any(|field| field.id == id)
            .then_some(())?;
        self.autofill.resolve(id, input, scene, layout)
    }

    pub fn owns_token(&self, token: i64) -> bool {
        self.token == token
    }

    pub fn accept(&mut self, target: &Target, edit: &Edit) -> bool {
        if self.focused.as_ref() != Some(target)
            || edit.token != self.token
            || edit.epoch != self.epoch
            || edit.serial <= self.serial
        {
            return false;
        }
        self.serial = edit.serial;
        self.observed.clone_from(&edit.value);
        self.composing = edit.kind == 1;
        self.applying = true;
        true
    }

    pub(crate) fn invalidate_client(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.serial = 0;
        self.composing = false;
    }

    pub fn finish_event(&mut self) {
        self.applying = false;
    }

    fn sync(
        &self,
        value: &str,
        selection: Range<usize>,
        active: bool,
        reopen_keyboard: bool,
    ) -> Result<(), String> {
        let start = value[..selection.start].encode_utf16().count() as i32;
        let end = value[..selection.end].encode_utf16().count() as i32;
        // SAFETY: AndroidApp retains the VM and Activity for this call.
        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr().cast()) };
        let raw = self.app.activity_as_ptr().cast();
        vm.attach_current_thread_for_scope(|env| -> jni::errors::Result<()> {
            // SAFETY: The Activity is borrowed for the duration of this JNI frame.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            let value = env.new_string(value)?;
            env.call_method(
                activity,
                jni_str!("syncTextInput"),
                jni_sig!("(JJJLjava/lang/String;IIIIIZZZ)V"),
                &[
                    JValue::Long(self.token),
                    JValue::Long(self.epoch),
                    JValue::Long(self.serial),
                    JValue::Object(value.as_ref()),
                    JValue::Int(start),
                    JValue::Int(end),
                    JValue::Int(self.mode.0),
                    JValue::Int(self.mode.1),
                    JValue::Int(self.assistance.into()),
                    JValue::Bool(self.sensitive),
                    JValue::Bool(active),
                    JValue::Bool(reopen_keyboard),
                ],
            )?;
            Ok(())
        })
        .map_err(|error| error.to_string())
    }
}

impl Drop for TextInput {
    fn drop(&mut self) {
        self.clear_focus();
        let _ = self.call_system_method(jni_str!("unmountSystemEvents"));
        if let Ok(mut editors) = EDITORS.lock() {
            editors.remove(&self.token);
        }
    }
}

fn input_mode(node: &Node, (return_key, fields): (ReturnKey, Option<[bool; 2]>)) -> (i32, i32) {
    let (input_type, default_action) = match (node.kind, node.input_type()) {
        (_, InputType::Password) => (1 | 0x80, 6),
        (ItemKind::SpinBox, _) | (_, InputType::Number) => (2 | 0x1000, 6),
        (ItemKind::DoubleSpinBox, _) | (_, InputType::Decimal) => (2 | 0x1000 | 0x2000, 6),
        (ItemKind::SearchField, _) | (_, InputType::Search) => (1, 3),
        (_, InputType::Email) => (1 | 0x20, 6),
        (_, InputType::Url) => (1 | 0x10, 6),
        (_, InputType::Tel) => (3, 6),
        (kind, _)
            if is_multiline_text_input(kind)
                || node.text_client().is_some_and(|client| client.multiline) =>
        {
            (1 | 0x20000, 1)
        }
        _ => (1, 6),
    };
    let mut action = match return_key {
        ReturnKey::Auto => default_action,
        ReturnKey::Go => 2, // EditorInfo.IME_ACTION_GO
        ReturnKey::Search => 3,
        ReturnKey::Send => 4,
        ReturnKey::Next => 5,
        ReturnKey::Done => 6,
        ReturnKey::Previous => 7,
    };
    if let Some([previous, next]) = fields {
        if previous {
            action |= 0x0400_0000; // EditorInfo.IME_FLAG_NAVIGATE_PREVIOUS
        }
        if next {
            action |= 0x0800_0000; // EditorInfo.IME_FLAG_NAVIGATE_NEXT
        }
    }
    (input_type, action)
}

extern "system" fn window_insets<'local>(
    _env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    token: i64,
    ime_top: i32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    let events = EDITORS
        .lock()
        .ok()
        .and_then(|editors| editors.get(&token).cloned());
    if let Some(events) = events {
        events.post(UserEvent::AndroidGeometry {
            token,
            insets: WindowInsets {
                ime_top: u32::try_from(ime_top).ok(),
                bars: (left >= 0).then_some([left as u32, top as u32, right as u32, bottom as u32]),
            },
        });
    }
}

#[doc(hidden)]
pub fn sampled_font_scale(env: &Env<'_>, sizes: &JFloatArray<'_>) -> Option<FontScale> {
    if sizes.is_null() || sizes.len(env).ok()? as usize != FontScale::SAMPLE_COUNT {
        return None;
    }
    let mut samples = [0.0; FontScale::SAMPLE_COUNT];
    sizes.get_region(env, 0, &mut samples).ok()?;
    FontScale::sampled(samples)
}

extern "system" fn system_appearance<'local>(
    mut env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    token: i64,
    text_scale: f32,
    font_sizes: JFloatArray<'local>,
    dark: bool,
    right_to_left: bool,
    increased_contrast: bool,
    bold_text: bool,
    reduce_motion: bool,
) {
    let events = EDITORS
        .lock()
        .ok()
        .and_then(|editors| editors.get(&token).cloned());
    if let Some(events) = events {
        let font_scale = env
            .with_env(|env| Ok::<_, jni::errors::Error>(sampled_font_scale(env, &font_sizes)))
            .resolve::<jni::errors::LogErrorAndDefault>();
        events.post(UserEvent::AndroidAppearance {
            token,
            font_scale,
            appearance: EmbeddedAppearance {
                color_scheme: if dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                },
                layout_direction: if right_to_left {
                    LayoutDirection::RightToLeft
                } else {
                    LayoutDirection::LeftToRight
                },
                text_scale,
                increased_contrast,
                bold_text,
                reduce_motion,
                ..EmbeddedAppearance::default()
            },
        });
    }
}

extern "system" fn system_back<'local>(
    _env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    token: i64,
    phase: i32,
    progress: f32,
) {
    let events = EDITORS
        .lock()
        .ok()
        .and_then(|editors| editors.get(&token).cloned());
    if let Some(events) = events {
        events.post(UserEvent::AndroidBack {
            token,
            phase,
            progress,
        });
    }
}

extern "system" fn edit_text<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    epoch: i64,
    serial: i64,
    kind: i32,
    value: JString<'local>,
    preedit: JString<'local>,
    start: i32,
    end: i32,
    anchor_start: i32,
    anchor_end: i32,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let events = EDITORS
            .lock()
            .ok()
            .and_then(|editors| editors.get(&token).cloned());
        if let Some(events) = events {
            let value = value.try_to_string(env)?;
            let preedit = preedit.try_to_string(env)?;
            let selected = if kind == 1 { &preedit } else { &value };
            let selection = byte_offset(selected, start.max(0) as usize)
                ..byte_offset(selected, end.max(0) as usize);
            let anchor = byte_offset(&value, anchor_start.max(0) as usize)
                ..byte_offset(&value, anchor_end.max(0) as usize);
            events.post(UserEvent::AndroidText(Edit {
                token,
                epoch,
                serial,
                kind,
                value,
                preedit,
                selection,
                anchor,
            }));
        }
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

extern "system" fn autofill_text<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    ids: JIntArray<'local>,
    values: JObjectArray<'local>,
) {
    let Some(events) = EDITORS
        .lock()
        .ok()
        .and_then(|editors| editors.get(&token).cloned())
    else {
        return;
    };
    env.with_env(|env| -> jni::errors::Result<()> {
        let length = ids.len(env)?;
        if length == 0 || values.len(env)? != length {
            return Ok(());
        }
        let mut field_ids = vec![0; length as usize];
        ids.get_region(env, 0, &mut field_ids)?;
        let changes = field_ids
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                env.with_local_frame(4, |env| {
                    let value = values.get_element(env, index)?;
                    Ok((id, env.cast_local::<JString>(value)?.try_to_string(env)?))
                })
            })
            .collect::<jni::errors::Result<Vec<_>>>()?;
        events.post(UserEvent::AndroidAutofill { token, changes });
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>();
}
