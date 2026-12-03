//! Asynchronous, application-provided Canvas images.
#[cfg(target_arch = "wasm32")]
use std::rc::Rc as SharedProvider;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as SharedProvider;
use std::{
    cell::RefCell,
    collections::hash_map::{Entry, HashMap},
    future::{Future, poll_fn},
    marker::PhantomData,
    pin::{Pin, pin},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    task::{Poll, Waker},
};
use xrack_runtime::TextureData2D;

type ProviderResult = Result<TextureData2D, String>;
#[cfg(not(target_arch = "wasm32"))]
type ImageFuture = Pin<Box<dyn Future<Output = ProviderResult> + Send>>;
#[cfg(target_arch = "wasm32")]
type ImageFuture = Pin<Box<dyn Future<Output = ProviderResult>>>;
#[cfg(not(target_arch = "wasm32"))]
type ImageProvider = dyn Fn(CanvasImageRequest) -> ImageFuture + Send + Sync;
#[cfg(target_arch = "wasm32")]
type ImageProvider = dyn Fn(CanvasImageRequest) -> ImageFuture;

struct Provider {
    generation: u64,
    load: SharedProvider<ImageProvider>,
}

thread_local! {
    static PROVIDERS: RefCell<HashMap<String, Provider>> = RefCell::default();
}

/// A request for pixels from a Canvas image provider.
pub struct CanvasImageRequest {
    /// Case-sensitive image ID, including any URL query or fragment.
    pub id: String,
    /// Requested dimensions. Zero denotes an unspecified axis.
    pub size: [u32; 2],
    cancellation: Cancellation,
}

impl CanvasImageRequest {
    /// CPU-intensive providers can check this between steps. A pending
    /// provider future is dropped automatically when the request is cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
}

#[derive(Clone, Default)]
pub(super) struct Cancellation(Arc<CancellationState>);

#[derive(Default)]
struct CancellationState {
    cancelled: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Cancellation {
    pub(super) fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    pub(super) fn cancel(&self) {
        let waker = {
            let mut waker = self.0.waker.lock().unwrap_or_else(PoisonError::into_inner);
            self.0.cancelled.store(true, Ordering::Release);
            waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub(super) async fn run<T>(
        &self,
        future: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let mut future = pin!(future);
        let result = poll_fn(|context| {
            {
                let mut waker = self.0.waker.lock().unwrap_or_else(PoisonError::into_inner);
                if self.is_cancelled() {
                    return Poll::Ready(Err("Canvas image request was cancelled".into()));
                }
                if waker
                    .as_ref()
                    .is_none_or(|waker| !waker.will_wake(context.waker()))
                {
                    *waker = Some(context.waker().clone());
                }
            }
            future.as_mut().poll(context)
        })
        .await;
        self.0
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        result
    }
}

/// Keeps a provider registered on the renderer's UI thread.
#[must_use]
pub struct CanvasImageRegistration {
    name: String,
    _ui_thread: PhantomData<Rc<()>>,
}

impl Drop for CanvasImageRegistration {
    fn drop(&mut self) {
        let _ = PROVIDERS.try_with(|providers| providers.borrow_mut().remove(&self.name));
    }
}

/// Supply generated RGBA pixels for `image://name/id`. The provider chooses
/// the output dimensions. The callback and its future run on the renderer's
/// image workers. Unloading an image drops its pending future.
#[cfg(not(target_arch = "wasm32"))]
pub fn register_canvas_image_provider<F>(
    name: &str,
    provider: impl Fn(CanvasImageRequest) -> F + Send + Sync + 'static,
) -> Result<CanvasImageRegistration, String>
where
    F: Future<Output = ProviderResult> + Send + 'static,
{
    register(
        name,
        SharedProvider::new(move |request| Box::pin(provider(request))),
    )
}

/// Supply generated RGBA pixels for `image://name/id`. The provider chooses
/// the output dimensions. The callback and its future run on the browser's
/// local executor. Unloading an image drops its pending future.
#[cfg(target_arch = "wasm32")]
pub fn register_canvas_image_provider<F>(
    name: &str,
    provider: impl Fn(CanvasImageRequest) -> F + 'static,
) -> Result<CanvasImageRegistration, String>
where
    F: Future<Output = ProviderResult> + 'static,
{
    register(
        name,
        SharedProvider::new(move |request| Box::pin(provider(request))),
    )
}

fn register(
    name: &str,
    provider: SharedProvider<ImageProvider>,
) -> Result<CanvasImageRegistration, String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err("invalid Canvas image provider name".into());
    }
    let name = name.to_ascii_lowercase();
    PROVIDERS.with(
        |providers| match providers.borrow_mut().entry(name.clone()) {
            Entry::Vacant(entry) => {
                static NEXT_PROVIDER: AtomicU64 = AtomicU64::new(1);
                let generation = NEXT_PROVIDER
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                    .map_err(|_| "Canvas image provider identities exhausted")?;
                entry.insert(Provider {
                    generation,
                    load: provider,
                });
                Ok(CanvasImageRegistration {
                    name,
                    _ui_thread: PhantomData,
                })
            }
            Entry::Occupied(_) => Err(format!(
                "Canvas image provider {name:?} is already registered"
            )),
        },
    )
}

pub(super) struct HostRequest {
    pub(super) generation: u64,
    provider: SharedProvider<ImageProvider>,
    id: String,
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
impl HostRequest {
    pub(super) async fn load(self, size: [u32; 2], cancellation: Cancellation) -> super::Loaded {
        let request = CanvasImageRequest {
            id: self.id,
            size,
            cancellation: cancellation.clone(),
        };
        let pixels = cancellation
            .run(async move { (self.provider)(request).await })
            .await?;
        let image = pixels
            .pixel_image()
            .ok_or("invalid Canvas provider pixels")?;
        super::loaded_png(image.size(), image.rgba().to_vec())
    }
}

pub(super) fn resolve(url: &str) -> Result<Option<HostRequest>, String> {
    let Some(rest) = url.strip_prefix("image:") else {
        return Ok(None);
    };
    let (name, id) = rest
        .strip_prefix("//")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(name, _)| !name.contains(['?', '#']))
        .ok_or("expected a Canvas image provider URL of the form image://name/id")?;
    let id = provider_id(id)?;
    PROVIDERS.with(|providers| {
        let providers = providers.borrow();
        let provider = providers
            .get(&name.to_ascii_lowercase())
            .ok_or_else(|| format!("Canvas image provider {name:?} is not registered"))?;
        Ok(Some(HostRequest {
            generation: provider.generation,
            provider: provider.load.clone(),
            id,
        }))
    })
}

fn provider_id(id: &str) -> Result<String, String> {
    // Decode spaces and Unicode without changing encoded URL punctuation.
    let mut pretty = Vec::with_capacity(id.len());
    let mut rest = id;
    while let Some(index) = rest.find('%') {
        pretty.extend_from_slice(&rest.as_bytes()[..index]);
        rest = &rest[index..];
        if let Some(byte) = rest
            .get(1..3)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .filter(|byte| *byte == b' ' || *byte >= 0x80)
        {
            pretty.push(byte);
            rest = &rest[3..];
        } else {
            pretty.push(b'%');
            rest = &rest[1..];
        }
    }
    pretty.extend_from_slice(rest.as_bytes());
    String::from_utf8(pretty).map_err(|_| "invalid Canvas image provider ID".into())
}
