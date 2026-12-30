//! Device-owned, single-flight compilation. No MLIR handle crosses threads.
//! Each slot publishes a complete immutable artifact, including failed builds.
use std::sync::{Arc, OnceLock};

pub(super) struct Slot<T>(OnceLock<Arc<OnceLock<Option<T>>>>);
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self(OnceLock::new())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pool(materials: bool) -> Option<&'static tokio::runtime::Runtime> {
    // Shader alternatives must make progress even when a large receiver
    // batch holds its driver thread. Keep one worker per class process-wide.
    static KERNELS: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    static MATERIALS: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    let (worker, name) = if materials {
        (&MATERIALS, "xrack-receiver-compile")
    } else {
        (&KERNELS, "xrack-xrs-compile")
    };
    worker
        .get_or_init(|| {
            tokio::runtime::Builder::new_current_thread()
                .thread_name(name)
                .max_blocking_threads(1)
                .thread_keep_alive(std::time::Duration::from_secs(60))
                .build()
                .ok()
        })
        .as_ref()
}

#[cfg(xrg_live)]
/// User-authored effects rely on their declared plan from the first draw.
/// Only optional replacements for an already resident kernel may warm
/// asynchronously by default. Explicit compile settings take precedence.
pub(super) fn background() -> bool {
    allow_background(false)
}
pub(super) fn prewarm() -> bool {
    allow_background(true)
}
fn allow_background(optional: bool) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let enabled = match std::env::var("XRACK_XRG_COMPILE").as_deref() {
            Ok(mode) => mode == "async",
            Err(_) => {
                optional
                    && crate::RenderOptimizer::configured() == crate::RenderOptimizer::Auto
                    && crate::rdg::adaptive()
            }
        };
        enabled && pool(false).is_some()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = optional;
        false
    }
}

impl<T> Slot<T> {
    #[cfg(any(test, xrg_live))]
    pub fn pending(&self) -> bool {
        self.0.get().is_some_and(|s| s.get().is_none())
    }
    pub fn get(&self) -> Option<&Option<T>> {
        self.0.get()?.get()
    }

    pub fn request<F>(&self, background: bool, prepare: impl FnOnce() -> F) -> Option<&T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Sync + 'static,
    {
        self.start(background, false, prepare)
    }

    #[cfg(xrg_live)]
    pub fn material<F>(&self, prepare: impl FnOnce() -> F) -> Option<&T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Sync + 'static,
    {
        self.start(true, true, prepare)
    }

    fn start<F>(
        &self,
        background: bool,
        _materials: bool,
        prepare: impl FnOnce() -> F,
    ) -> Option<&T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Sync + 'static,
    {
        let result = self.0.get_or_init(|| {
            let output = Arc::new(OnceLock::new());
            let task = prepare();
            let run = move || {
                task()
                    .inspect_err(|error| tracing::warn!(%error,"XRS compile fallback"))
                    .ok()
            };
            if background {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(worker) = pool(_materials) {
                    let weak = Arc::downgrade(&output);
                    drop(worker.spawn_blocking(move || {
                        // Skip queued jobs whose device has already been dropped.
                        if let Some(target) = weak.upgrade() {
                            let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                                .unwrap_or_else(|_| {
                                    tracing::warn!("XRS background build panicked");
                                    None
                                });
                            let _ = target.set(value);
                        }
                    }));
                    return output;
                }
                let _ = output.set(None);
            } else {
                let _ = output.set(run());
            }
            output
        });
        result.get()?.as_ref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[cfg(xrg_live)]
    #[test]
    fn kernel_can_publish_while_receiver_is_waiting() {
        use std::sync::mpsc::channel;
        let receiver = Slot::default();
        let kernel = Slot::default();
        let (release, stop) = channel();
        let (started, start) = channel();
        let (ready, result) = channel();
        let timeout = std::time::Duration::from_secs(5);
        receiver.material(|| {
            move || {
                started.send(()).unwrap();
                stop.recv_timeout(timeout).map_err(|e| e.to_string())?;
                Ok(7)
            }
        });
        start.recv_timeout(timeout).unwrap();
        assert!(receiver.pending());
        kernel.request(true, || {
            move || {
                ready.send(()).unwrap();
                Ok(42)
            }
        });
        result.recv_timeout(timeout).unwrap();
        assert!(receiver.pending());
        release.send(()).unwrap();
        assert_eq!(receiver.0.get().unwrap().wait(), &Some(7));
        assert_eq!(kernel.0.get().unwrap().wait(), &Some(42));
    }
    #[test]
    fn outstanding_job_never_blocks_or_compiles_twice() {
        let slot = Slot::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let (sent, done) = std::sync::mpsc::channel();
        assert!(
            slot.request(true, || move || {
                rx.recv_timeout(std::time::Duration::from_secs(5))
                    .map_err(|e| e.to_string())?;
                sent.send(()).unwrap();
                Ok(33)
            })
            .is_none()
        );
        for _ in 0..100 {
            assert!(
                slot.request(true, || || panic!("duplicate build"))
                    .is_none()
            );
        }
        tx.send(()).unwrap();
        done.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(slot.0.get().unwrap().wait(), &Some(33));
        assert_eq!(
            slot.request(true, || || panic!("duplicate build")),
            Some(&33)
        );
        let bad = Slot::<i32>::default();
        assert!(bad.request(false, || || Err("rejected".into())).is_none());
        assert_eq!(bad.get(), Some(&None));
        assert!(
            bad.request(false, || || panic!("duplicate error"))
                .is_none()
        );
    }
}
