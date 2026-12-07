//! Bridge NativeActivity drag callbacks to the thread that owns XRack layout.
use crate::{Application, UserEvent, desktop::WindowEvents, mobile_view::has_file_drop_target};
use android_activity::AndroidApp;
use jni::{
    EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str,
    objects::{JObject, JObjectArray, JString, JValue},
    refs::Global,
};
use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::Duration,
};
use xrack_layout::{FileDragInput, Point, Target};
use xrack_runtime::Component;

// Android requests the target's answer before it releases the native drag event.
// Decline a drop if the layout thread is stalled instead of stalling the Activity.
const DROP_DECISION_TIMEOUT: Duration = Duration::from_millis(48);

static NEXT_TOKEN: AtomicI64 = AtomicI64::new(1);
static REGISTRY: LazyLock<Mutex<HashMap<i64, Arc<Callbacks>>>> = LazyLock::new(Mutex::default);

struct Callbacks {
    events: WindowEvents,
    enabled: AtomicBool,
    hover: Mutex<Option<Hover>>,
}

struct Hover {
    sequence: u64,
    pixels: Option<Point>,
}

pub(crate) enum Event {
    Hover,
    Drop {
        sequence: u64,
        pixels: Point,
        reply: SyncSender<bool>,
    },
    Finished {
        sequence: u64,
        result: Result<Copies, String>,
    },
}

pub(crate) struct Copies {
    vm: JavaVM,
    batch: Global<JObject<'static>>,
    paths: Arc<[String]>,
}

impl Drop for Copies {
    fn drop(&mut self) {
        let _ = self.vm.attach_current_thread_for_scope(|env| {
            env.call_method(&self.batch, jni_str!("close"), jni_sig!("()V"), &[])?;
            Ok::<_, jni::errors::Error>(())
        });
    }
}

struct Destination {
    sequence: u64,
    point: Point,
    target: Target,
}

pub(crate) struct Bridge {
    app: AndroidApp,
    token: i64,
    callbacks: Arc<Callbacks>,
    destination: Option<Destination>,
}

impl Bridge {
    pub(crate) fn new(app: AndroidApp, events: WindowEvents) -> Result<Self, String> {
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let callbacks = Arc::new(Callbacks {
            events,
            enabled: AtomicBool::new(true),
            hover: Mutex::default(),
        });
        REGISTRY
            .lock()
            .map_err(|error| error.to_string())?
            .insert(token, callbacks.clone());
        let bridge = Self {
            app,
            token,
            callbacks,
            destination: None,
        };
        super::directory::with_activity(&bridge.app, |env, activity| {
            let class = env.get_object_class(activity)?;
            // SAFETY: These functions implement the Kotlin instance methods with exactly these descriptors.
            unsafe {
                env.register_native_methods(&class, &[
                    NativeMethod::from_raw_parts(jni_str!("fileDropCanStart"), jni_str!("(J)Z"), can_start as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("fileDropOffer"), jni_str!("(JJFFZ)Z"), offer as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("fileDropLeave"), jni_str!("(JJ)V"), leave as *mut c_void),
                    NativeMethod::from_raw_parts(jni_str!("fileDropFinish"), jni_str!("(JJLdev/xrack/platform/XRackOpenedDocuments;[Ljava/lang/String;Ljava/lang/String;)Z"), finish as *mut c_void),
                ])?;
            }
            env.call_method(
                activity,
                jni_str!("mountFileDrops"),
                jni_sig!("(J)V"),
                &[JValue::Long(token)],
            )?;
            Ok(())
        })?;
        Ok(bridge)
    }

    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.callbacks.enabled.store(enabled, Ordering::Relaxed);
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Ok(mut registry) = REGISTRY.lock() {
            registry.remove(&self.token);
        }
        let _ = super::directory::with_activity(&self.app, |env, activity| {
            env.call_method(
                activity,
                jni_str!("unmountFileDrops"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.token)],
            )?;
            Ok(())
        });
    }
}

fn callbacks(token: i64) -> Option<Arc<Callbacks>> {
    REGISTRY.lock().ok()?.get(&token).cloned()
}

impl Callbacks {
    fn hover(&self, token: i64, hover: Hover) {
        let Ok(mut pending) = self.hover.lock() else {
            return;
        };
        let needs_wake = pending.replace(hover).is_none();
        drop(pending);
        if needs_wake {
            self.events
                .post(UserEvent::AndroidFileDrop(token, Event::Hover));
        }
    }
}

extern "system" fn can_start(_: EnvUnowned<'_>, _: JObject<'_>, token: i64) -> bool {
    callbacks(token).is_some_and(|callbacks| callbacks.enabled.load(Ordering::Relaxed))
}

extern "system" fn offer(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    token: i64,
    sequence: i64,
    x: f32,
    y: f32,
    drop: bool,
) -> bool {
    let Some(callbacks) = callbacks(token) else {
        return false;
    };
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    let sequence = sequence as u64;
    let pixels = Point { x, y };
    if !drop {
        callbacks.hover(
            token,
            Hover {
                sequence,
                pixels: Some(pixels),
            },
        );
        return true;
    }
    let (reply, answer) = sync_channel(1);
    callbacks.events.post(UserEvent::AndroidFileDrop(
        token,
        Event::Drop {
            sequence,
            pixels,
            reply,
        },
    )) && answer.recv_timeout(DROP_DECISION_TIMEOUT).unwrap_or(false)
}

extern "system" fn leave(_: EnvUnowned<'_>, _: JObject<'_>, token: i64, sequence: i64) {
    if let Some(callbacks) = callbacks(token) {
        callbacks.hover(
            token,
            Hover {
                sequence: sequence as u64,
                pixels: None,
            },
        );
    }
}

extern "system" fn finish<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    token: i64,
    sequence: i64,
    batch: JObject<'local>,
    paths: JObjectArray<'local, JString<'local>>,
    error: JString<'local>,
) -> bool {
    env.with_env(|env| -> jni::errors::Result<bool> {
        let Some(callbacks) = callbacks(token) else {
            return Ok(false);
        };
        let result = if !error.is_null() {
            Err(error.try_to_string(env)?)
        } else if batch.is_null() {
            return Ok(false);
        } else {
            let paths = (0..paths.len(env)?)
                .map(|index| paths.get_element(env, index)?.try_to_string(env))
                .collect::<jni::errors::Result<Vec<_>>>()?;
            Ok(Copies {
                vm: env.get_java_vm()?,
                batch: env.new_global_ref(&batch)?,
                paths: paths.into(),
            })
        };
        Ok(callbacks.events.post(UserEvent::AndroidFileDrop(
            token,
            Event::Finished {
                sequence: sequence as u64,
                result,
            },
        )))
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

impl<C: Component> Application<C> {
    pub(crate) fn android_file_drop(&mut self, token: i64, event: Event) {
        let Some(state) = &mut self.state else { return };
        let Some(bridge) = state
            .android_file_drop
            .as_mut()
            .filter(|bridge| bridge.token == token)
        else {
            return;
        };
        let window = state.window.id();
        let scale = state.window.scale_factor() as f32;
        let logical = |pixels: Point| Point {
            x: pixels.x / scale,
            y: pixels.y / scale,
        };
        match event {
            Event::Hover => {
                let Some(hover) = bridge
                    .callbacks
                    .hover
                    .lock()
                    .ok()
                    .and_then(|mut hover| hover.take())
                else {
                    return;
                };
                let input = match hover.pixels {
                    Some(pixels) => FileDragInput::Offered {
                        sequence: hover.sequence,
                        point: logical(pixels),
                        extensions: [None].into(),
                    },
                    None => FileDragInput::Left {
                        sequence: hover.sequence,
                    },
                };
                self.update_native_file_drag(window, input);
            }
            Event::Drop {
                sequence,
                pixels,
                reply,
            } => {
                let point = logical(pixels);
                let target = self.frame.layout().and_then(|layout| {
                    self.input.file_drop_scope(layout).target_for_extensions(
                        self.frame.scene(),
                        layout,
                        point,
                        &[None],
                    )
                });
                let accepted = target.is_some();
                // Complete the Activity's handshake before dispatching any XRack callbacks.
                if reply.send(accepted).is_ok() {
                    bridge.destination = target.map(|target| Destination {
                        sequence,
                        point,
                        target,
                    });
                }
                self.update_native_file_drag(window, FileDragInput::Left { sequence });
            }
            Event::Finished { sequence, result } => {
                let Some(Destination { point, target, .. }) =
                    bridge.destination.take_if(|drop| drop.sequence == sequence)
                else {
                    return;
                };
                if self.sync_base_scene() {
                    self.prepare_frame(self.transition_epoch.elapsed());
                }
                match result {
                    Ok(copies) => {
                        let input = FileDragInput::Copied {
                            sequence,
                            point,
                            paths: copies.paths.clone(),
                            target,
                        };
                        if self.update_native_file_drag(window, input) {
                            self.android_dropped_files.push(copies);
                        }
                    }
                    Err(message) => {
                        self.update_native_file_drag(
                            window,
                            FileDragInput::Failed {
                                sequence,
                                point,
                                extensions: [None].into(),
                                target,
                                message,
                            },
                        );
                    }
                }
            }
        }
    }

    pub(crate) fn sync_android_file_drop(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let enabled = has_file_drop_target(self.frame.scene());
        if let Some(bridge) = &state.android_file_drop {
            bridge.set_enabled(enabled);
        } else if enabled && let Some(events) = self.events.clone() {
            match Bridge::new(state.android_app.clone(), events) {
                Ok(bridge) => state.android_file_drop = Some(bridge),
                Err(error) => self.fail(error),
            }
        }
    }
}
