//! Device-local speculative transfers. Only immutable inputs and wgpu handles
//! cross threads. The renderer owns the flight, the caches and all bindings.
use super::super::{MeshBuffers, MeshCache, mesh_buffer};
use super::Images;
use std::sync::{Arc, mpsc};
use xrack_assets::{AssetPool, Preload};
use xrack_runtime::{
    SceneScope,
    scene_effect::{BufferInput, ExternalTexture},
    scene3d::Mesh3D,
};

const BUDGET: usize = 48 << 20;
const WORKERS: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Key {
    Geometry(usize),
    Image(usize),
}

pub(super) struct Flight<T> {
    // Dropping this ticket cancels the result, even on a replacement list
    // whose first element happens to be the same asset.
    _scope: SceneScope,
    reply: mpsc::Receiver<T>,
}

pub(super) enum Transfer<T> {
    Queued(Flight<T>),
    Busy,
    Ready(T),
    Inline,
}

pub(super) struct Stream {
    pool: AssetPool<Key, ()>,
    trace: bool,
}

impl Stream {
    pub(super) fn new() -> Self {
        Self {
            pool: AssetPool::new(BUDGET, WORKERS),
            trace: std::env::var_os("XRACK_STREAM_TRACE").is_some_and(|v| v == "1"),
        }
    }

    pub(super) fn poll(&mut self) {
        for (key, error) in self.pool.poll() {
            if self.trace {
                eprintln!("XRack stream failed {key:?} {error}");
            }
        }
        self.pool.trim();
    }

    fn stage<T: Send + 'static>(
        &mut self,
        flight: &mut Option<Flight<T>>,
        key: Key,
        bytes: usize,
        load: impl FnOnce() -> T + Send + 'static,
    ) -> Transfer<T> {
        if let Some(active) = flight.take() {
            return match active.reply.try_recv() {
                Ok(value) => Transfer::Ready(value),
                Err(mpsc::TryRecvError::Empty) => Transfer::Queued(active),
                Err(mpsc::TryRecvError::Disconnected) => Transfer::Inline,
            };
        }
        // A single oversized resource takes both lanes' byte allowance.
        // Do not starve it or force a large upload on the caller's thread.
        let charge = bytes.clamp(1, BUDGET);
        if !self.pool.worker_available()
            || self.pool.pending(&key)
            || charge > BUDGET.saturating_sub(self.pool.usage().loading_bytes)
        {
            return Transfer::Busy;
        }
        let (tx, reply) = mpsc::sync_channel(1);
        let scope = SceneScope::new();
        let trace = self.trace;
        match self.pool.preload(key, charge, scope.token(), move |token| {
            let start = std::time::Instant::now();
            let result = load();
            let live = token.is_alive() && tx.send(result).is_ok();
            if trace {
                let kind = match key {
                    Key::Image(_) => "image",
                    Key::Geometry(_) => "mesh",
                };
                eprintln!(
                    "XRack stream kind={kind} bytes={bytes} worker_us={} live={live}",
                    start.elapsed().as_micros()
                );
            }
            Ok(())
        }) {
            Ok(Preload::Pending) => Transfer::Queued(Flight {
                _scope: scope,
                reply,
            }),
            Ok(Preload::Ready(_)) => Transfer::Busy,
            Err(_) => Transfer::Inline,
        }
    }

    pub(super) fn mesh(
        &mut self,
        flight: &mut Option<Flight<MeshBuffers>>,
        cache: &MeshCache,
        device: &wgpu::Device,
        kind: &Mesh3D,
    ) -> Transfer<MeshBuffers> {
        let Mesh3D::Imported(data) = kind else {
            return Transfer::Inline;
        };
        // The regular renderer owns mutable poses, procedural geometry and
        // line/point expansion. Static skinned source buffers are immutable.
        if data.wide_points().is_some()
            || data.wide_lines().is_some()
            || data.model_blend_primitive().is_some()
            || data.instance_blend_primitive().is_some()
            || kind.model_blend().is_some()
        {
            return Transfer::Inline;
        }
        let id = Arc::as_ptr(data.vertex_streams()) as usize;
        if cache.geometry.contains_key(&(id, false, None, None)) {
            *flight = None;
            return Transfer::Inline;
        }
        let storage = cache.storage_geometry;
        // Conservative admission estimate covers interleaved attributes,
        // indices, influences and the staging copy for ordinary triangles.
        let bytes = kind.vertices().len().saturating_mul(160);
        let device = device.clone();
        let mesh = kind.clone();
        self.stage(flight, Key::Geometry(id), bytes, move || {
            mesh_buffer(&device, &mesh, false, None, storage)
        })
    }

    pub(super) fn image(
        &mut self,
        flight: &mut Option<Flight<Images>>,
        images: &Images,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &BufferInput,
    ) -> Transfer<Images> {
        let Some(ExternalTexture::Image(source)) = input.external_texture() else {
            return Transfer::Inline;
        };
        let size = source.image.size();
        if images.has_image(&source.image)
            || size
                .into_iter()
                .any(|s| s > device.limits().max_texture_dimension_2d)
        {
            *flight = None;
            return Transfer::Inline;
        }
        let id = Arc::as_ptr(&source.image) as usize;
        let bytes = (size[0] as usize)
            .saturating_mul(size[1] as usize)
            .saturating_mul(8);
        let device = device.clone();
        let queue = queue.clone();
        let image = source.image.clone();
        let color = source.color;
        let sampling = input.sampling;
        self.stage(flight, Key::Image(id), bytes, move || {
            let mut staged = Images::default();
            staged.sampled_input_view(&device, &queue, &image, color, sampling);
            staged
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_idle(stream: &mut Stream) {
        let end = Instant::now() + Duration::from_secs(10);
        while stream.pool.usage().loading_bytes != 0 {
            assert!(Instant::now() < end);
            stream.poll();
            std::thread::yield_now();
        }
    }

    #[test]
    fn replacement_releases_capacity_without_publishing_old_data() {
        let mut stream = Stream::new();
        let (unlock, wait) = mpsc::channel::<()>();
        let key = Key::Geometry(5);
        let Transfer::Queued(old) = stream.stage(&mut None, key, BUDGET + 1, move || {
            let _ = wait.recv();
            11
        }) else {
            panic!("first transfer was not admitted")
        };
        assert!(matches!(
            stream.stage(&mut None, key, 8, || 0),
            Transfer::Busy
        ));
        assert!(matches!(
            stream.stage(&mut None, Key::Image(2), 8, || 0),
            Transfer::Busy
        ));
        drop(old);
        drop(unlock);
        wait_idle(&mut stream);
        let Transfer::Queued(next) = stream.stage(&mut None, key, 32, || 22) else {
            panic!("retry was not admitted")
        };
        wait_idle(&mut stream);
        assert!(matches!(
            stream.stage(&mut Some(next), key, 32, || 33),
            Transfer::Ready(22)
        ));
    }

    #[test]
    fn bounded_workers_and_no_duplicate_in_flight() {
        let mut stream = Stream::new();
        let Transfer::Queued(a) = stream.stage(&mut None, Key::Image(1), 4, || 1) else {
            panic!()
        };
        assert!(matches!(
            stream.stage(&mut None, Key::Image(1), 4, || 1),
            Transfer::Busy
        ));
        let Transfer::Queued(b) = stream.stage(&mut None, Key::Geometry(1), 4, || 2) else {
            panic!()
        };
        assert!(matches!(
            stream.stage(&mut None, Key::Image(3), 4, || 3),
            Transfer::Busy
        ));
        wait_idle(&mut stream);
        assert_eq!(a.reply.recv().unwrap(), 1);
        assert_eq!(b.reply.recv().unwrap(), 2);
    }
}
