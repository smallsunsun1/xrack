//! Frame-local timestamp hook for painter passes. The owner of the
//! submission supplies query slots and handles asynchronous readback.
use std::cell::RefCell;
#[cfg(target_family = "wasm")]
use std::rc::Rc;
#[cfg(target_family = "wasm")]
type Provider = Rc<dyn Fn(&str) -> Option<(wgpu::QuerySet, u32)>>;
#[cfg(not(target_family = "wasm"))]
type Provider = std::sync::Arc<dyn Fn(&str) -> Option<(wgpu::QuerySet, u32)> + Send + Sync>;

/// Preserve the active timestamp collector across an owned canvas handoff.
#[derive(Clone)]
pub struct Snapshot(Option<Provider>);
impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot").finish_non_exhaustive()
    }
}
/// Capture the provider, never a borrow of the caller's thread-local state.
pub fn snapshot() -> Snapshot {
    Snapshot(CURRENT.with(|s| s.borrow().clone()))
}
impl Snapshot {
    /// Install the same collector for the duration of worker encoding.
    pub fn enter(self) -> Scope {
        scope(self.0)
    }
}
thread_local! { static CURRENT: RefCell<Option<Provider>> = const {RefCell::new(None)}; }

#[must_use]
#[derive(Default)]
pub struct Scope(Option<Provider>);
impl std::fmt::Debug for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scope").finish_non_exhaustive()
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|current| current.replace(self.0.take()));
    }
}
pub fn scope(provider: Option<Provider>) -> Scope {
    Scope(CURRENT.with(|current| current.replace(provider)))
}

pub fn render<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    descriptor: &wgpu::RenderPassDescriptor<'_>,
) -> wgpu::RenderPass<'a> {
    if descriptor.timestamp_writes.is_none()
        && let Some((set, index)) = CURRENT
            .with(|current| current.borrow().as_ref()?(descriptor.label.unwrap_or("UI pass")))
    {
        let mut timed = descriptor.clone();
        timed.timestamp_writes = Some(wgpu::RenderPassTimestampWrites {
            query_set: &set,
            beginning_of_pass_write_index: Some(index),
            end_of_pass_write_index: Some(index + 1),
        });
        return encoder.begin_render_pass(&timed);
    }
    encoder.begin_render_pass(descriptor)
}
