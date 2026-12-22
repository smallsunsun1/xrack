//! Runtime support for `xrackc --emit web-bindings`.
mod values;

use super::{Backend, Options, WebApp, mount};
use crate::{Component, Connection, WeakComponent};
use js_sys::{Array, Promise};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub use js_sys::Function;
pub use values::*;
pub use web_sys::HtmlCanvasElement;

#[wasm_bindgen]
pub struct WebSubscription {
    connection: Connection,
}

impl WebSubscription {
    pub fn new(connection: Connection) -> Self {
        Self { connection }
    }
}

#[wasm_bindgen]
impl WebSubscription {
    #[wasm_bindgen(getter)]
    pub fn connected(&self) -> bool {
        self.connection.is_connected()
    }

    pub fn disconnect(&self) {
        self.connection.disconnect();
    }
}

pub fn callback(value: JsValue) -> Result<Function, JsValue> {
    value.dyn_into().map_err(|_| invalid("expected a callback"))
}

pub fn call(handler: &Function, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let values = Array::new();
    for arg in args {
        values.push(arg);
    }
    handler.apply(&JsValue::UNDEFINED, &values)
}

// Callbacks entered from a JS method report failures to that caller. A handler
// invoked by a native UI event has no JS caller and reports to the console.
// Keep a stack because handlers can call other generated methods synchronously.
#[derive(Clone, Default)]
pub struct Errors(Rc<RefCell<Vec<Option<JsValue>>>>);

impl Errors {
    fn report(&self, error: JsValue) {
        if let Some(slot) = self.0.borrow_mut().last_mut() {
            slot.get_or_insert(error);
        } else {
            web_sys::console::error_1(&error);
        }
    }

    fn run<T>(&self, action: impl FnOnce() -> Result<T, JsValue>) -> Result<T, JsValue> {
        self.0.borrow_mut().push(None);
        let result = action();
        match self.0.borrow_mut().pop().flatten() {
            Some(error) => Err(error),
            None => result,
        }
    }

    pub fn notify(&self, action: impl FnOnce() -> Result<JsValue, JsValue>) {
        match action() {
            Err(e) => self.report(e),
            Ok(value) => {
                if let Ok(promise) = value.dyn_into::<Promise>() {
                    spawn_local(async move {
                        if let Err(error) = JsFuture::from(promise).await {
                            web_sys::console::error_1(&error);
                        }
                    });
                }
            }
        }
    }

    pub fn value<T: WebValue + Default>(
        &self,
        action: impl FnOnce() -> Result<JsValue, JsValue>,
    ) -> T {
        match action().and_then(|v| T::decode(&v)) {
            Ok(value) => value,
            Err(e) => {
                self.report(e);
                T::default()
            }
        }
    }
}

pub struct Bound<C> {
    app: WebApp,
    weak: WeakComponent<C>,
    errors: Errors,
}

impl<C: Component + 'static> Bound<C> {
    pub async fn mount(
        canvas: HtmlCanvasElement,
        ui: C,
        weak: WeakComponent<C>,
        font: Option<Vec<u8>>,
        backend: Option<String>,
    ) -> Result<Self, JsValue> {
        let options = Options {
            fonts: font.into_iter().map(|bytes| (bytes, 0)).collect(),
            backend: match backend.as_deref() {
                Some("auto") | None => Backend::Auto,
                Some("webgpu") => Backend::WebGpu,
                Some("webgl2") => Backend::WebGl2,
                _ => return Err(invalid("expected auto, webgpu or webgl2")),
            },
        };
        Ok(Self {
            app: mount(canvas, ui, options).await?,
            weak,
            errors: Errors::default(),
        })
    }

    pub fn backend(&self) -> String {
        self.app.backend()
    }

    pub fn errors(&self) -> Errors {
        self.errors.clone()
    }

    pub fn read<T>(&self, action: impl FnOnce(&mut C) -> Result<T, JsValue>) -> Result<T, JsValue> {
        let mut instance = self
            .weak
            .upgrade()
            .ok_or_else(|| invalid("component was unmounted"))?;
        self.errors.run(|| action(&mut instance))
    }

    pub fn edit<T>(&self, action: impl FnOnce(&mut C) -> Result<T, JsValue>) -> Result<T, JsValue> {
        let result = self.read(action);
        self.app.request_redraw();
        result
    }
}
