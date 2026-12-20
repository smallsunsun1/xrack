use super::{DevicePrograms, gpu};
use lru::LruCache;
use std::{
    future::Future,
    hash::Hash,
    num::{NonZeroU32, NonZeroUsize},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, Weak,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    task::{Context, Poll, Waker},
    time::Instant,
};

/// Cumulative counters plus current occupancy of a single device's object cache.
#[derive(Clone, Copy, Debug, Default)]
pub struct CacheStats {
    /// Reused shader modules.
    pub shader_hits: u64,
    /// Reused graphics pipelines.
    pub render_hits: u64,
    /// Reused compute pipelines.
    pub compute_hits: u64,
    /// Successful object creations, including layouts.
    pub builds: u64,
    /// Evicted descriptors, including layouts.
    pub evictions: u64,
    /// Failed creations, never published to the cache.
    pub failures: u64,
    /// Time spent creating objects, across all calling threads.
    pub build_ns: u64,
    /// Concurrent requests joined to an in-progress creation.
    pub joined: u64,
    /// Number of resident shader, render and compute entries, respectively.
    pub resident: [usize; 3],
    /// Bytes charged for WGSL keys.
    pub source_bytes: usize,
}

#[derive(Default)]
struct Counts {
    builds: AtomicU64,
    evictions: AtomicU64,
    failures: AtomicU64,
    joined: AtomicU64,
    build_ns: AtomicU64,
}

type Slot<T> = Arc<OnceLock<Option<T>>>;

struct Table<K, V> {
    items: LruCache<K, (Slot<V>, usize)>,
    bytes: usize,
    budget: usize,
}
struct Pool<K, V> {
    hits: AtomicU64,
    table: Mutex<Table<K, V>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|err| err.into_inner())
}

impl<K: Clone + Hash + Eq, V: Clone> Pool<K, V> {
    fn new(cap: usize, budget: usize) -> Self {
        Self {
            hits: AtomicU64::new(0),
            table: Mutex::new(Table {
                items: LruCache::new(NonZeroUsize::new(cap).unwrap_or(NonZeroUsize::MIN)),
                bytes: 0,
                budget,
            }),
        }
    }
    fn clear(&self) {
        let mut t = lock(&self.table);
        t.items.clear();
        t.bytes = 0;
    }
    fn get(
        &self,
        device: &gpu::Device,
        counts: &Counts,
        key: K,
        bytes: usize,
        build: impl Fn() -> V,
    ) -> V {
        let (slot, inserted) = {
            let mut t = lock(&self.table);
            if bytes > t.budget {
                drop(t);
                return build();
            }
            if let Some((v, _)) = t.items.get(&key) {
                (v.clone(), false)
            } else {
                let slot = Arc::new(OnceLock::new());
                while t.items.len() >= t.items.cap().get() || t.bytes + bytes > t.budget {
                    if let Some((_, (_, cost))) = t.items.pop_lru() {
                        t.bytes -= cost;
                        counts.evictions.fetch_add(1, Relaxed);
                    } else {
                        break;
                    }
                }
                t.bytes += bytes;
                t.items.put(key.clone(), (slot.clone(), bytes));
                (slot, true)
            }
        };
        if !inserted && slot.get().is_none() {
            counts.joined.fetch_add(1, Relaxed);
        }
        // Never hold the registry or an LRU lock across a driver call.
        let mut made = false;
        let value = slot.get_or_init(|| {
            made = true;
            let start = Instant::now();
            let guard = device.push_error_scope(gpu::ErrorFilter::Validation);
            let v = build();
            let result = guard.pop();
            let mut result = std::pin::pin!(result);
            let valid = matches!(
                result
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop())),
                Poll::Ready(None)
            );
            counts.build_ns.fetch_add(
                start.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                Relaxed,
            );
            if valid {
                counts.builds.fetch_add(1, Relaxed);
                Some(v)
            } else {
                counts.failures.fetch_add(1, Relaxed);
                None
            }
        });
        if let Some(v) = value {
            if !made {
                self.hits.fetch_add(1, Relaxed);
            }
            return v.clone();
        }
        let mut t = lock(&self.table);
        if t.items
            .peek(&key)
            .is_some_and(|(s, _)| Arc::ptr_eq(s, &slot))
            && let Some((_, cost)) = t.items.pop(&key)
        {
            t.bytes -= cost;
        }
        drop(t);
        // A validation failure must be visible to the caller's own error
        // scope, including for repeated invalid requests on another thread.
        build()
    }
}

#[derive(Clone, Hash, PartialEq, Eq, Debug)]
struct Stage {
    module: gpu::ShaderModule,
    entry: Option<String>,
    constants: Vec<(String, u64)>,
    zero: bool,
}
impl Stage {
    fn new(
        module: &gpu::ShaderModule,
        entry: Option<&str>,
        options: &gpu::PipelineCompilationOptions<'_>,
    ) -> Self {
        Self {
            module: module.clone(),
            entry: entry.map(str::to_owned),
            constants: options
                .constants
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_bits()))
                .collect(),
            zero: options.zero_initialize_workgroup_memory,
        }
    }
    fn constants(&self) -> Vec<(&str, f64)> {
        self.constants
            .iter()
            .map(|(k, v)| (k.as_str(), f64::from_bits(*v)))
            .collect()
    }
    fn options<'a>(&self, constants: &'a [(&'a str, f64)]) -> gpu::PipelineCompilationOptions<'a> {
        gpu::PipelineCompilationOptions {
            constants,
            zero_initialize_workgroup_memory: self.zero,
        }
    }
}

#[derive(Clone, Hash, PartialEq, Eq, Debug)]
struct VertexLayout(u64, gpu::VertexStepMode, Vec<gpu::VertexAttribute>);
#[derive(Clone, Hash, PartialEq, Eq, Debug)]
struct Graphics {
    layout: Option<gpu::PipelineLayout>,
    vertex: Stage,
    buffers: Vec<Option<VertexLayout>>,
    primitive: gpu::PrimitiveState,
    depth: Option<gpu::DepthStencilState>,
    multisample: gpu::MultisampleState,
    pixel: Option<(Stage, Vec<Option<gpu::ColorTargetState>>)>,
    views: Option<NonZeroU32>,
    cache: Option<gpu::PipelineCache>,
}
impl Graphics {
    fn new(d: &gpu::RenderPipelineDescriptor<'_>) -> Self {
        let v = &d.vertex;
        Self {
            layout: d.layout.cloned(),
            vertex: Stage::new(v.module, v.entry_point, &v.compilation_options),
            buffers: v
                .buffers
                .iter()
                .map(|b| {
                    b.as_ref()
                        .map(|b| VertexLayout(b.array_stride, b.step_mode, b.attributes.to_vec()))
                })
                .collect(),
            primitive: d.primitive,
            depth: d.depth_stencil.clone(),
            multisample: d.multisample,
            pixel: d.fragment.as_ref().map(|f| {
                (
                    Stage::new(f.module, f.entry_point, &f.compilation_options),
                    f.targets.to_vec(),
                )
            }),
            views: d.multiview_mask,
            cache: d.cache.cloned(),
        }
    }
    fn prepare(&self, device: &gpu::Device, label: Option<&str>) {
        let vc = self.vertex.constants();
        let fc = self
            .pixel
            .as_ref()
            .map(|(s, _)| s.constants())
            .unwrap_or_default();
        let buffers: Vec<_> = self
            .buffers
            .iter()
            .map(|b| {
                b.as_ref().map(
                    |VertexLayout(stride, mode, attrs)| gpu::VertexBufferLayout {
                        array_stride: *stride,
                        step_mode: *mode,
                        attributes: attrs,
                    },
                )
            })
            .collect();
        device.cached_render_pipeline(&gpu::RenderPipelineDescriptor {
            label,
            layout: self.layout.as_ref(),
            vertex: gpu::VertexState {
                module: &self.vertex.module,
                entry_point: self.vertex.entry.as_deref(),
                buffers: &buffers,
                compilation_options: self.vertex.options(&vc),
            },
            primitive: self.primitive,
            depth_stencil: self.depth.clone(),
            multisample: self.multisample,
            fragment: self.pixel.as_ref().map(|(f, targets)| gpu::FragmentState {
                module: &f.module,
                entry_point: f.entry.as_deref(),
                compilation_options: f.options(&fc),
                targets,
            }),
            multiview_mask: self.views,
            cache: self.cache.as_ref(),
        });
    }
}
#[derive(Clone, Hash, PartialEq, Eq, Debug)]
struct Compute(
    Option<gpu::PipelineLayout>,
    Stage,
    Option<gpu::PipelineCache>,
);
impl Compute {
    fn new(d: &gpu::ComputePipelineDescriptor<'_>) -> Self {
        Self(
            d.layout.cloned(),
            Stage::new(d.module, d.entry_point, &d.compilation_options),
            d.cache.cloned(),
        )
    }
    fn prepare(&self, device: &gpu::Device, label: Option<&str>) {
        let c = self.1.constants();
        device.cached_compute_pipeline(&gpu::ComputePipelineDescriptor {
            label,
            layout: self.0.as_ref(),
            module: &self.1.module,
            entry_point: self.1.entry.as_deref(),
            compilation_options: self.1.options(&c),
            cache: self.2.as_ref(),
        });
    }
}

#[derive(Clone, Hash, PartialEq, Eq, Debug)]
enum Request {
    Shader(Arc<str>),
    ComputeSource(Arc<str>, String),
    Graphics(Box<Graphics>),
    Compute(Compute),
}
/// An owned device-local descriptor for background preparation.
/// The label is retained for validation but is not part of the identity.
#[derive(Clone, Debug)]
pub struct PipelineRequest(Option<String>, Request);
impl PartialEq for PipelineRequest {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}
impl Eq for PipelineRequest {}
impl Hash for PipelineRequest {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.1.hash(state)
    }
}
impl PipelineRequest {
    /// Prepare WGSL without borrowing external memory.
    pub fn shader(label: &str, source: impl Into<Arc<str>>) -> Self {
        Self(Some(label.to_owned()), Request::Shader(source.into()))
    }
    /// Prepare a WGSL compute module and an inferred-layout kernel in a
    /// single job, without creating the module on the foreground thread.
    pub fn compute_wgsl(label: &str, source: impl Into<Arc<str>>, entry: &str) -> Self {
        Self(
            Some(label.to_owned()),
            Request::ComputeSource(source.into(), entry.to_owned()),
        )
    }
    /// Own the complete graphics descriptor, including shader and layout handles.
    pub fn render(d: &gpu::RenderPipelineDescriptor<'_>) -> Self {
        Self(
            d.label.map(str::to_owned),
            Request::Graphics(Box::new(Graphics::new(d))),
        )
    }
    /// Own the complete compute descriptor, including its specialization.
    pub fn compute(d: &gpu::ComputePipelineDescriptor<'_>) -> Self {
        Self(
            d.label.map(str::to_owned),
            Request::Compute(Compute::new(d)),
        )
    }
    /// Charge owned queue storage separately from GPU objects.
    pub fn source_bytes(&self) -> usize {
        match &self.1 {
            Request::Shader(s) | Request::ComputeSource(s, _) => s.len(),
            _ => 0,
        }
    }
    /// Compile on the owning device, normally called on a worker inside an error scope.
    pub fn prepare(&self, device: &gpu::Device) {
        let label = self.0.as_deref();
        match &self.1 {
            Request::Shader(s) => {
                device.cached_shader_module(gpu::ShaderModuleDescriptor {
                    label,
                    source: gpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(s)),
                });
            }
            Request::ComputeSource(src, entry) => {
                let module = device.cached_shader_module(gpu::ShaderModuleDescriptor {
                    label,
                    source: gpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(src)),
                });
                let _ = device.cached_compute_pipeline(&gpu::ComputePipelineDescriptor {
                    label,
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                });
            }
            Request::Graphics(g) => g.prepare(device, label),
            Request::Compute(c) => c.prepare(device, label),
        }
    }
}

type LayoutKey = (Vec<Option<gpu::BindGroupLayout>>, u32);
struct Inner {
    device: gpu::Device,
    identity: fn(&gpu::Device) -> Option<usize>,
    address: Option<usize>,
    driver: OnceLock<gpu::PipelineCache>,
    counts: Counts,
    shaders: Pool<Arc<str>, gpu::ShaderModule>,
    variants: Pool<(&'static str, u64), gpu::ShaderModule>,
    bindings: Pool<Vec<gpu::BindGroupLayoutEntry>, gpu::BindGroupLayout>,
    layouts: Pool<LayoutKey, gpu::PipelineLayout>,
    graphics: Pool<Graphics, gpu::RenderPipeline>,
    compute: Pool<Compute, gpu::ComputePipeline>,
}

// Only live owners keep a device alive. Worker lookups and secondary
// canvases find the same cache without modifying WGPU's public handle types.
static REGISTRY: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());
fn find(device: &gpu::Device) -> Option<Arc<Inner>> {
    if !ProgramCache::enabled() {
        return None;
    }
    lock(&REGISTRY)
        .iter()
        .filter_map(Weak::upgrade)
        .find(|s| s.device == *device && s.address.is_some() && (s.identity)(device) == s.address)
}

/// An owner of bounded GPU objects. Never shared between different devices.
#[derive(Clone)]
pub struct ProgramCache(Arc<Inner>);
impl std::fmt::Debug for ProgramCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.stats().fmt(f)
    }
}
impl ProgramCache {
    /// Global comparison switch. Native renderers normally enable the cache.
    pub fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("XRACK_PROGRAM_CACHE").is_none_or(|v| v != "0"))
    }
    /// False when the backend cannot prove device identity, or caching is disabled.
    pub fn active(&self) -> bool {
        Self::enabled() && self.0.address.is_some()
    }
    /// Memoize an engine-owned generated module by its complete, versioned
    /// recipe. Never key user-provided source or IR by its diagnostic label.
    #[doc(hidden)]
    pub fn builtin_shader(
        device: &gpu::Device,
        family: &'static str,
        variant: u64,
        make: impl Fn() -> gpu::ShaderModule,
    ) -> gpu::ShaderModule {
        let Some(c) = find(device) else {
            return make();
        };
        c.variants
            .get(device, &c.counts, (family, variant), 0, make)
    }
    /// Snapshot device-local requests. This is useful when preparing a
    /// previously visited scene after trimming the object cache.
    pub fn requests(&self) -> Vec<PipelineRequest> {
        let mut out = Vec::new();
        for (src, (slot, _)) in lock(&self.0.shaders.table).items.iter() {
            if matches!(slot.get(), Some(Some(_))) {
                out.push(PipelineRequest(None, Request::Shader(src.clone())));
            }
        }
        for (key, (slot, _)) in lock(&self.0.graphics.table).items.iter() {
            if matches!(slot.get(), Some(Some(_))) {
                out.push(PipelineRequest(
                    None,
                    Request::Graphics(Box::new(key.clone())),
                ));
            }
        }
        for (key, (slot, _)) in lock(&self.0.compute.table).items.iter() {
            if matches!(slot.get(), Some(Some(_))) {
                out.push(PipelineRequest(None, Request::Compute(key.clone())));
            }
        }
        out
    }

    /// Join the cache for this device or create it.
    #[doc(hidden)]
    pub fn attach(device: &gpu::Device, identity: fn(&gpu::Device) -> Option<usize>) -> Self {
        let address = identity(device);
        let mut all = lock(&REGISTRY);
        all.retain(|v| v.strong_count() != 0);
        if let Some(old) = all
            .iter()
            .filter_map(Weak::upgrade)
            .find(|c| address.is_some() && c.device == *device && c.address == address)
        {
            return Self(old);
        }
        let cache = Arc::new(Inner {
            device: device.clone(),
            identity,
            address,
            driver: OnceLock::new(),
            counts: Counts::default(),
            shaders: Pool::new(192, 32 * 1024 * 1024),
            variants: Pool::new(64, usize::MAX),
            bindings: Pool::new(256, usize::MAX),
            layouts: Pool::new(256, usize::MAX),
            graphics: Pool::new(512, usize::MAX),
            compute: Pool::new(256, usize::MAX),
        });
        all.push(Arc::downgrade(&cache));
        Self(cache)
    }
    /// Attach a shared driver cache before the first draw on this device.
    #[doc(hidden)]
    pub fn attach_driver(&self, cache: gpu::PipelineCache) -> Result<(), String> {
        self.0
            .driver
            .set(cache)
            .map_err(|_| "a driver cache is already attached to this device".into())
    }
    /// Snapshot cumulative counters and occupancy.
    pub fn stats(&self) -> CacheStats {
        let c = &self.0;
        let (shaders, source_bytes) = {
            let t = lock(&c.shaders.table);
            (t.items.len(), t.bytes)
        };
        CacheStats {
            shader_hits: c.shaders.hits.load(Relaxed) + c.variants.hits.load(Relaxed),
            render_hits: c.graphics.hits.load(Relaxed),
            compute_hits: c.compute.hits.load(Relaxed),
            builds: c.counts.builds.load(Relaxed),
            joined: c.counts.joined.load(Relaxed),
            evictions: c.counts.evictions.load(Relaxed),
            failures: c.counts.failures.load(Relaxed),
            build_ns: c.counts.build_ns.load(Relaxed),
            resident: [
                shaders + lock(&c.variants.table).items.len(),
                lock(&c.graphics.table).items.len(),
                lock(&c.compute.table).items.len(),
            ],
            source_bytes,
        }
    }
    /// Release cache ownership. Live bind groups, pipelines and frames remain valid.
    pub fn trim(&self) {
        self.0.graphics.clear();
        self.0.compute.clear();
        self.0.layouts.clear();
        self.0.bindings.clear();
        self.0.shaders.clear();
        self.0.variants.clear();
    }
}
impl DevicePrograms for gpu::Device {
    fn cached_shader_module(&self, d: gpu::ShaderModuleDescriptor<'_>) -> gpu::ShaderModule {
        if let gpu::ShaderSource::Wgsl(text) = &d.source
            && let Some(c) = find(self)
        {
            c.shaders.get(
                self,
                &c.counts,
                Arc::from(text.as_ref()),
                text.len(),
                || self.create_shader_module(d.clone()),
            )
        } else {
            self.create_shader_module(d)
        }
    }
    fn cached_bind_group_layout(
        &self,
        d: &gpu::BindGroupLayoutDescriptor<'_>,
    ) -> gpu::BindGroupLayout {
        let Some(c) = find(self) else {
            return self.create_bind_group_layout(d);
        };
        c.bindings.get(self, &c.counts, d.entries.to_vec(), 0, || {
            self.create_bind_group_layout(d)
        })
    }
    fn cached_pipeline_layout(&self, d: &gpu::PipelineLayoutDescriptor<'_>) -> gpu::PipelineLayout {
        let Some(c) = find(self) else {
            return self.create_pipeline_layout(d);
        };
        c.layouts.get(
            self,
            &c.counts,
            (
                d.bind_group_layouts.iter().map(|b| b.cloned()).collect(),
                d.immediate_size,
            ),
            0,
            || self.create_pipeline_layout(d),
        )
    }
    fn cached_render_pipeline(&self, d: &gpu::RenderPipelineDescriptor<'_>) -> gpu::RenderPipeline {
        static TRACE: OnceLock<bool> = OnceLock::new();
        let timer = (*TRACE
            .get_or_init(|| std::env::var_os("XRACK_PIPELINE_TRACE").is_some_and(|v| v == "1")))
        .then(Instant::now);
        let pipeline = super::PipelineActivity::measure(false, || {
            let Some(c) = find(self) else {
                return super::PipelineActivity::measure(true, || self.create_render_pipeline(d));
            };
            c.graphics.get(self, &c.counts, Graphics::new(d), 0, || {
                if d.cache.is_none()
                    && let Some(driver) = c.driver.get()
                {
                    let mut desc = d.clone();
                    desc.cache = Some(driver);
                    super::PipelineActivity::measure(true, || self.create_render_pipeline(&desc))
                } else {
                    super::PipelineActivity::measure(true, || self.create_render_pipeline(d))
                }
            })
        });
        if let Some(elapsed) = timer.map(|t| t.elapsed())
            && elapsed.as_millis() >= 10
        {
            eprintln!("XRack pipeline {} us {:?}", elapsed.as_micros(), d.label);
        }
        pipeline
    }
    fn cached_compute_pipeline(
        &self,
        d: &gpu::ComputePipelineDescriptor<'_>,
    ) -> gpu::ComputePipeline {
        super::PipelineActivity::measure(false, || {
            let Some(c) = find(self) else {
                return super::PipelineActivity::measure(true, || self.create_compute_pipeline(d));
            };
            c.compute.get(self, &c.counts, Compute::new(d), 0, || {
                if d.cache.is_none()
                    && let Some(driver) = c.driver.get()
                {
                    let mut desc = d.clone();
                    desc.cache = Some(driver);
                    super::PipelineActivity::measure(true, || self.create_compute_pipeline(&desc))
                } else {
                    super::PipelineActivity::measure(true, || self.create_compute_pipeline(d))
                }
            })
        })
    }
}
