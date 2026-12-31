//! Private storage and ordered native hooks for a named render feature.
use crate::{
    SceneExtensionCaptureInput, SceneExtensionPrepare, SceneExtensionRegistration,
    SceneExtensionRender, SceneRenderExtension, register_scene_extension, render_graph::PassGraph,
};
use std::sync::{Arc, Weak};
use std::{cell::RefCell, collections::BTreeMap};

/// A producer may write only its declared scratch buffers and has no other
/// observable side effects. Color passes always execute in declaration order.
pub trait RenderFeaturePlugin: 'static {
    fn declare(&self, graph: &mut RenderFeatureGraph) -> Result<(), String>;
    fn prepare(
        &self,
        pass: &str,
        _context: &mut SceneExtensionPrepare<'_>,
        _resources: FeatureResources<'_>,
    ) -> Result<(), String> {
        Err(format!("missing prepare callback for {pass}"))
    }
    fn execute(
        &self,
        pass: &str,
        _context: &mut SceneExtensionRender<'_>,
        _resources: FeatureResources<'_>,
    ) -> Result<(), String> {
        Err(format!("missing color callback for {pass}"))
    }
    fn captures(&self) -> &'static [SceneExtensionCaptureInput] {
        &[]
    }
}

#[derive(Clone, Debug)]
struct Task {
    name: &'static str,
    reads: Vec<&'static str>,
    writes: Vec<&'static str>,
    #[cfg(xrg_live)]
    weight: u32,
}

/// Each buffer has one producer. A color task consumes the resolved viewport
/// and may request sampled depth. Its output is the next task's color input.
#[derive(Default)]
pub struct RenderFeatureGraph {
    feature: Option<crate::RenderFeature>,
    passes: Option<crate::rdg::FeaturePasses>,
    slices: std::collections::BTreeSet<&'static str>,
    storage: BTreeMap<&'static str, u64>,
    tasks: Vec<Task>,
    kernels: BTreeMap<usize, Kernel>,
    depth: bool,
    required: wgpu::Features,
    limit: Option<u64>,
}

impl RenderFeatureGraph {
    /// Declare ordinary RDG operations for the pre-color part of this
    /// extension. Registered programs record into the viewport encoder.
    /// A raw pass calls the plugin's prepare method with scoped bindings.
    pub fn passes(&mut self) -> &mut crate::rdg::FrameGraph {
        &mut self.passes.get_or_insert_default().graph
    }
    /// Import one of the single-sample attachments listed in captures().
    pub fn capture_texture(
        &mut self,
        name: &str,
        kind: crate::rdg::Kind,
        input: SceneExtensionCaptureInput,
    ) -> Result<crate::rdg::Resource, String> {
        self.passes
            .get_or_insert_default()
            .capture(name, kind, input)
    }
    /// Seal a post-color callback. Each callback consumes the prior color,
    /// plus the explicit graph views listed here, in declaration order.
    pub fn color_pass(
        &mut self,
        name: &str,
        reads: impl IntoIterator<Item = crate::rdg::Use>,
        depth: bool,
    ) -> Result<(), String> {
        self.passes.get_or_insert_default().draw(name, reads)?;
        self.depth |= depth;
        Ok(())
    }
    /// Inspect the compiled producer and callback schedule before registration.
    pub fn plan(&self) -> Result<crate::rdg::Plan, String> {
        if self.feature.is_some() {
            return Err("built-in render features are planned for a concrete view".into());
        }
        if let Some(p) = &self.passes {
            self.check_pass_mode()?;
            return p.preview(self.limit);
        }
        Ok(self.compile()?.plan)
    }
    fn check_pass_mode(&self) -> Result<(), String> {
        if !self.tasks.is_empty() || !self.storage.is_empty() || self.feature.is_some() {
            return Err("a frame graph owns all feature storage and callbacks".into());
        }
        Ok(())
    }
    /// Declare a built-in group, authored graph or offline package. The
    /// renderer owns its execution, so no prepare or color hook is required.
    pub fn feature(&mut self, feature: crate::RenderFeature) -> Result<(), String> {
        if self.feature.is_some() {
            return Err("duplicate feature declaration".into());
        }
        self.feature = Some(feature);
        Ok(())
    }
    pub fn images(
        &mut self,
        output: &str,
        passes: impl IntoIterator<Item = crate::RenderFeaturePass>,
    ) -> Result<(), String> {
        self.feature(crate::RenderFeature::new(output, passes)?)
    }
    pub fn storage(&mut self, name: &'static str, bytes: u64) -> Result<(), String> {
        if name.trim().is_empty()
            || bytes == 0
            || !bytes.is_multiple_of(4)
            || self.storage.contains_key(name)
        {
            return Err(format!(
                "duplicate or invalid feature storage {name:?} ({bytes} bytes)"
            ));
        }
        self.storage.insert(name, bytes);
        Ok(())
    }
    /// Permit reuse between non-overlapping, differently sized results.
    /// Use FeatureResources::storage_binding for these buffers.
    pub fn storage_slice(&mut self, name: &'static str, bytes: u64) -> Result<(), String> {
        self.storage(name, bytes)?;
        self.slices.insert(name);
        Ok(())
    }
    /// Declare and execute an immutable-input WGSL pass. The renderer owns
    /// pipeline creation, zeroing, binding, dispatch and compatible batching.
    /// Map all live group-zero storage bindings to feature buffer names.
    pub fn dispatch_wgsl(
        &mut self,
        name: &'static str,
        source: &str,
        entry: &str,
        bindings: &[(u32, &'static str)],
        grid: [u32; 3],
        weight: u32,
    ) -> Result<(), String> {
        use crate::rdg::{Access, BindingKind, ShaderInterface};
        let shader = ShaderInterface::wgsl(source)?;
        let ep = shader.entry(entry)?;
        if ep.stage != wgpu::naga::ShaderStage::Compute {
            return Err("expected compute entry".into());
        }
        if grid.contains(&0)
            || ep.workgroup_size.contains(&0)
            || bindings.len() != ep.bindings.len()
        {
            return Err(format!(
                "invalid dispatch extent or binding count for {name}"
            ));
        }
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        for b in &ep.bindings {
            if b.group != 0 || b.kind != BindingKind::Buffer {
                return Err("expected group zero buffers".into());
            }
            let mut matches = bindings.iter().filter(|(id, _)| *id == b.binding);
            let &(_, resource) = matches
                .next()
                .ok_or_else(|| format!("missing binding {}", b.binding))?;
            if matches.next().is_some() {
                return Err("duplicate storage binding".into());
            }
            if self
                .storage
                .get(resource)
                .is_none_or(|bytes| *bytes < b.minimum_bytes)
            {
                return Err(format!("missing or undersized storage {resource}"));
            }
            match b.access {
                Some(Access::StorageRead) => reads.push(resource),
                Some(Access::StorageWrite) => writes.push(resource),
                _ => {
                    return Err(
                        "feature storage requires immutable inputs and fresh outputs".into(),
                    );
                }
            }
        }
        let local = ep.workgroup_size;
        self.prepare(name, &reads, &writes, weight)?;
        self.kernels.insert(
            self.tasks.len() - 1,
            Kernel {
                source: source.to_owned(),
                entry: entry.to_owned(),
                bindings: bindings.to_vec(),
                grid,
                local,
            },
        );
        Ok(())
    }
    pub fn require(&mut self, features: wgpu::Features) {
        self.required |= features;
    }
    pub fn scratch_limit(&mut self, bytes: u64) {
        self.limit = Some(bytes);
    }
    pub fn prepare(
        &mut self,
        name: &'static str,
        reads: &[&'static str],
        writes: &[&'static str],
        weight: u32,
    ) -> Result<(), String> {
        if writes.is_empty() {
            return Err("a preparation task must produce a buffer".into());
        }
        self.add(name, reads, writes, weight)
    }
    pub fn color(
        &mut self,
        name: &'static str,
        reads: &[&'static str],
        depth: bool,
    ) -> Result<(), String> {
        self.add(name, reads, &[], 0)?;
        self.depth |= depth;
        Ok(())
    }
    fn add(
        &mut self,
        name: &'static str,
        reads: &[&'static str],
        writes: &[&'static str],
        weight: u32,
    ) -> Result<(), String> {
        if name.trim().is_empty() || self.tasks.iter().any(|p| p.name == name) {
            return Err(format!("duplicate or empty feature task {name:?}"));
        }
        #[cfg(not(xrg_live))]
        let _ = weight;
        self.tasks.push(Task {
            name,
            reads: reads.to_vec(),
            writes: writes.to_vec(),
            #[cfg(xrg_live)]
            weight,
        });
        Ok(())
    }

    fn compile(&self) -> Result<Layout, String> {
        let mut writers = BTreeMap::new();
        for (i, task) in self.tasks.iter().enumerate() {
            for &name in &task.writes {
                if !self.storage.contains_key(name) || writers.insert(name, i).is_some() {
                    return Err(format!(
                        "missing declaration or duplicate writer for {name:?}"
                    ));
                }
            }
        }
        let mut graph = PassGraph::default();
        let mut edges = Vec::new();
        let mut output = None;
        for (i, task) in self.tasks.iter().enumerate() {
            let mut inputs = task
                .reads
                .iter()
                .map(|name| {
                    writers
                        .get(name)
                        .copied()
                        .ok_or_else(|| format!("missing producer for {name:?}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if task.writes.is_empty() {
                inputs.extend(output.replace(i));
            }
            // Establish SSA dominance for the builder. The compiler is the
            // only component allowed to reorder inputs for performance.
            let mut seen = std::collections::BTreeSet::new();
            inputs.retain(|id| seen.insert(*id));
            graph.add(i, &inputs);
            edges.push(inputs);
        }
        let output = output.ok_or("a feature requires a color output")?;
        let phase = |i: usize| u8::from(self.tasks[i].writes.is_empty());
        // Validate forward references and reject cycles, including those in
        // disconnected declarations. XRG must see the entire input graph.
        let declarations = graph.order(&(0..self.tasks.len()).collect::<Vec<_>>(), phase)?;
        #[cfg(xrg_live)]
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
            && crate::optimization::view_mlir()
        {
            return self.allocate(self.lower(&declarations, &edges, output)?);
        }
        // A portable caller can provide arbitrary native callbacks. Preserve
        // its declared dependencies without sorting work by a second cost model.
        if declarations.len() != self.tasks.len() {
            return Err("incomplete feature declarations".into());
        }
        self.allocate(graph.order(&[output], phase)?)
    }

    #[cfg(xrg_live)]
    fn lower(
        &self,
        declarations: &[usize],
        edges: &[Vec<usize>],
        output: usize,
    ) -> Result<Vec<usize>, String> {
        use xrg_plans::graph::{Op, RenderGraph};
        let mut graph = RenderGraph::default();
        let mut ids = BTreeMap::new();
        for &index in declarations {
            let task = &self.tasks[index];
            let inputs = edges[index]
                .iter()
                .map(|v| ids.get(v).copied().ok_or("missing feature edge"))
                .collect::<Result<Vec<_>, _>>()?;
            let id = if task.writes.is_empty() {
                graph.add(task.name, Op::Raster, &inputs)?
            } else {
                graph.weighted(task.name, &inputs, task.weight)?
            };
            ids.insert(index, id);
        }
        graph.output(*ids.get(&output).ok_or("missing feature output")?)?;
        let (plan, _) = graph.compile(false)?;
        let mut seen = vec![false; self.tasks.len()];
        let mut order = Vec::new();
        let mut drawing = false;
        for id in plan.order {
            let &i = declarations.get(id.index()).ok_or("unknown feature task")?;
            if seen[i]
                || edges[i].iter().any(|&input| !seen[input])
                || drawing && !self.tasks[i].writes.is_empty()
            {
                return Err("invalid feature dependency order".into());
            }
            drawing |= self.tasks[i].writes.is_empty();
            seen[i] = true;
            order.push(i);
        }
        if !seen[output] || order.last() != Some(&output) {
            return Err("incomplete feature schedule".into());
        }
        Ok(order)
    }

    fn allocate(&self, order: Vec<usize>) -> Result<Layout, String> {
        use crate::rdg::{Access, FrameGraph, Kind, Pipe};
        let mut graph = FrameGraph::default();
        let mut handles = BTreeMap::new();
        let mut previous = None;
        for &i in &order {
            let task = &self.tasks[i];
            let mut uses = Vec::new();
            for &name in &task.reads {
                let id: crate::rdg::Resource =
                    *handles.get(name).ok_or("feature read before write")?;
                uses.push(id.all(Access::StorageRead));
            }
            for &name in &task.writes {
                let id = if self.slices.contains(name) {
                    graph.storage_slice(name, self.storage[name])?
                } else {
                    graph.resource(
                        name,
                        Kind::Buffer {
                            bytes: self.storage[name],
                        },
                        false,
                    )
                };
                handles.insert(name, id);
                uses.push(id.all(Access::StorageWrite));
            }
            let color = task.writes.is_empty();
            let index = graph.pass(
                task.name,
                if color { Pipe::Graphics } else { Pipe::Compute },
                uses,
                color,
            );
            if color && let Some(before) = previous.replace(index) {
                graph.depends_on(index, before)?;
            }
        }
        // Preserve the compiler's order unless a verified alternative actually
        // removes a physical allocation. All color callbacks are fixed fences.
        let plan = if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
            graph.compile(false)?
        } else {
            graph.compile_packed(false, self.limit)?
        };
        if plan.passes.len() != order.len() {
            return Err("inconsistent feature liveness".into());
        }
        let order: Vec<_> = plan.passes.iter().map(|p| order[p.index]).collect();
        let bytes = plan.allocated_bytes;
        let mut bindings = BTreeMap::new();
        for (name, id) in handles {
            bindings.insert(
                name,
                plan.lifetime(id)
                    .and_then(|v| v.slot)
                    .ok_or("missing feature allocation")?,
            );
        }
        let slots = plan
            .slots
            .iter()
            .map(|k| match k {
                Kind::Buffer { bytes } => Ok(*bytes),
                _ => Err("non-buffer feature slot"),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if self.limit.is_some_and(|limit| bytes > limit) {
            return Err(format!("feature requires {bytes} bytes of live storage"));
        }
        // All producers of a plugin are recorded together. A slot reaching
        // the color phase remains private while other plugins prepare.
        let mut shareable = vec![true; slots.len()];
        for &i in &order {
            if self.tasks[i].writes.is_empty() {
                for name in &self.tasks[i].reads {
                    shareable[bindings[name]] = false;
                }
            }
        }
        Ok(Layout {
            slices: self.slices.iter().map(|&k| (k, self.storage[k])).collect(),
            plan,
            shareable,
            order,
            bindings,
            sizes: slots,
            bytes,
        })
    }
}

#[test]
fn feature_graph_reflected_slices_hold_only_live_bytes() -> Result<(), String> {
    let code = r#"
    @group(0) @binding(0) var<storage,read> input:array<u32>;
    @group(0) @binding(1) var<storage,read_write> output:array<u32>;
    @compute @workgroup_size(1) fn run(){output[0]=input[0]+1u;}
    "#;
    let mut g = RenderFeatureGraph::default();
    g.storage_slice("large", 4096)?;
    g.storage_slice("small", 1024)?;
    g.storage("middle", 256)?;
    g.prepare("first", &[], &["large"], 1)?;
    g.dispatch_wgsl(
        "second",
        code,
        "run",
        &[(0, "large"), (1, "middle")],
        [1; 3],
        1,
    )?;
    g.dispatch_wgsl(
        "third",
        code,
        "run",
        &[(0, "middle"), (1, "small")],
        [1; 3],
        1,
    )?;
    g.color("draw", &["small"], false)?;
    g.scratch_limit(4352);
    let layout = g.compile()?;
    assert_eq!(layout.bindings["large"], layout.bindings["small"]);
    assert_eq!(layout.bytes, 4352);
    assert!(
        g.dispatch_wgsl("bad", code, "run", &[(1, "middle")], [1; 3], 1)
            .is_err()
    );
    Ok(())
}

#[test]
fn feature_graph_pass_validation_precedes_resource_allocation() -> Result<(), String> {
    use crate::rdg::{Access, Kind, Pipe};
    let mut f = RenderFeatureGraph::default();
    let kind = Kind::Buffer { bytes: 16 };
    let a = f.passes().resource("data", kind, false);
    assert!(
        f.color_pass("invalid", [a.all(Access::StorageWrite)], false)
            .is_err()
    );
    assert!(f.plan().is_err());
    f.passes().clear_buffer("clear", a, 0..16)?;
    f.color_pass("use", [a.all(Access::StorageRead)], false)?;
    assert_eq!(f.plan()?.passes.len(), 2);
    f.scratch_limit(15);
    assert!(f.plan().is_err());
    f.scratch_limit(16);
    f.passes().pass("late", Pipe::Copy, [], true);
    assert!(f.plan().is_err());
    let mut g = RenderFeatureGraph::default();
    let image = g.passes().resource(
        "external",
        Kind::Image {
            size: [1, 1],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        true,
    );
    g.color_pass("read", [image.all(Access::Sample)], false)?;
    assert!(g.plan().is_err());
    let mut mixed = RenderFeatureGraph::default();
    mixed.storage("native", 16)?;
    mixed.color_pass("color", [], false)?;
    assert!(mixed.plan().is_err());
    Ok(())
}

struct Layout {
    slices: BTreeMap<&'static str, u64>,
    plan: crate::rdg::Plan,
    shareable: Vec<bool>,
    order: Vec<usize>,
    bindings: BTreeMap<&'static str, usize>,
    sizes: Vec<u64>,
    bytes: u64,
}

/// Access only the input views and outputs declared for this pass. All
/// writes belong to the supplied encoder. Retaining a handle or performing
/// an out-of-band queue write would bypass the verified lifetime.
#[derive(Clone, Copy)]
pub struct FeatureResources<'a> {
    name: &'a str,
    source: FeatureBindings<'a>,
}
#[derive(Clone, Copy)]
enum FeatureBindings<'a> {
    Storage {
        task: &'a Task,
        layout: &'a Layout,
        buffers: &'a [Arc<wgpu::Buffer>],
    },
    Graph {
        bindings: crate::rdg::Bindings<'a>,
        bytes: u64,
    },
}
impl<'a> FeatureResources<'a> {
    fn storage(task: &'a Task, layout: &'a Layout, buffers: &'a [Arc<wgpu::Buffer>]) -> Self {
        Self {
            name: task.name,
            source: FeatureBindings::Storage {
                task,
                layout,
                buffers,
            },
        }
    }
    fn graph(name: &'a str, bindings: crate::rdg::Bindings<'a>, bytes: u64) -> Self {
        Self {
            name,
            source: FeatureBindings::Graph { bindings, bytes },
        }
    }
    pub fn buffer(&self, name: &str) -> Result<&'a wgpu::Buffer, String> {
        match self.source {
            FeatureBindings::Graph { bindings, .. } => bindings.named_buffer(name),
            FeatureBindings::Storage { layout, .. } if layout.slices.contains_key(name) => {
                Err(format!("use storage_binding for {name}"))
            }
            FeatureBindings::Storage { .. } => self.backing(name),
        }
    }
    pub fn storage_binding(&self, name: &str) -> Result<wgpu::BufferBinding<'a>, String> {
        match self.source {
            FeatureBindings::Graph { bindings, .. } => bindings.named_storage(name),
            FeatureBindings::Storage { layout, .. } => {
                let buffer = self.backing(name)?;
                let size = layout
                    .slices
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| buffer.size());
                Ok(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size),
                })
            }
        }
    }
    /// Narrow the view to the mip and layer interval of this pass.
    pub fn texture_view(
        &self,
        name: &str,
        dimension: wgpu::TextureViewDimension,
    ) -> Result<wgpu::TextureView, String> {
        match self.source {
            FeatureBindings::Graph { bindings, .. } => bindings.named_texture(name, dimension),
            FeatureBindings::Storage { .. } => Err(format!("no texture declared for {name}")),
        }
    }
    fn backing(&self, name: &str) -> Result<&'a wgpu::Buffer, String> {
        let FeatureBindings::Storage {
            task,
            layout,
            buffers,
        } = self.source
        else {
            return Err("missing storage declarations".into());
        };
        if !task.reads.contains(&name) && !task.writes.contains(&name) {
            return Err(format!("undeclared access to {name:?} by {}", task.name));
        }
        layout
            .bindings
            .get(name)
            .and_then(|&i| buffers.get(i))
            .map(Arc::as_ref)
            .ok_or_else(|| format!("unbound feature buffer {name:?}"))
    }
    pub fn scratch_bytes(&self) -> u64 {
        match self.source {
            FeatureBindings::Storage { layout, .. } => layout.bytes,
            FeatureBindings::Graph { bytes, .. } => bytes,
        }
    }
}

/// Per-renderer weak references. Dropping the final registration releases
/// its allocations. Equal-sized slots used together never alias.
#[derive(Default)]
pub(crate) struct Scratch(Vec<(bool, Weak<wgpu::Buffer>)>);
impl Scratch {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bytes(&self) -> u64 {
        self.0
            .iter()
            .filter_map(|(_, b)| b.upgrade())
            .map(|b| b.size())
            .sum()
    }
    fn allocate(
        &mut self,
        device: &wgpu::Device,
        layout: &Layout,
    ) -> (Vec<Arc<wgpu::Buffer>>, u64) {
        self.0.retain(|(_, b)| b.strong_count() > 0);
        let mut buffers = Vec::with_capacity(layout.sizes.len());
        let mut bytes = 0;
        for (&size, &share) in layout.sizes.iter().zip(&layout.shareable) {
            let cached = if share {
                self.0
                    .iter()
                    .filter(|(shared, _)| *shared)
                    .filter_map(|(_, b)| b.upgrade())
                    .find(|b| {
                        b.size() == size && !buffers.iter().any(|other| Arc::ptr_eq(b, other))
                    })
            } else {
                None
            };
            let entry = cached.unwrap_or_else(|| {
                bytes += size;
                let b = Arc::new(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("XRack render feature scratch"),
                    size,
                    mapped_at_creation: false,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                }));
                self.0.push((share, Arc::downgrade(&b)));
                b
            });
            buffers.push(entry);
        }
        (buffers, bytes)
    }
}

struct Kernel {
    source: String,
    entry: String,
    bindings: Vec<(u32, &'static str)>,
    grid: [u32; 3],
    local: [u32; 3],
}
struct CompiledKernel {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    grid: [u32; 3],
}
impl CompiledKernel {
    fn command(&self) -> crate::rdg::Dispatch<'_> {
        crate::rdg::Dispatch {
            pipeline: &self.pipeline,
            groups: std::slice::from_ref(&self.group),
            grid: self.grid,
        }
    }
}
impl Kernel {
    fn compile(
        &self,
        d: &wgpu::Device,
        resources: FeatureResources<'_>,
    ) -> Result<CompiledKernel, String> {
        use xrack_painter::renderer::programs::DevicePrograms as _;
        let limits = d.limits();
        let [x, y, z] = self.local;
        if self
            .grid
            .iter()
            .any(|&v| v > limits.max_compute_workgroups_per_dimension)
            || x > limits.max_compute_workgroup_size_x
            || y > limits.max_compute_workgroup_size_y
            || z > limits.max_compute_workgroup_size_z
            || x.saturating_mul(y).saturating_mul(z) > limits.max_compute_invocations_per_workgroup
            || self.bindings.len() > limits.max_storage_buffers_per_shader_stage as usize
            || self
                .bindings
                .iter()
                .any(|(i, _)| *i >= limits.max_bindings_per_bind_group)
        {
            return Err(format!("{} exceeds device compute limits", resources.name));
        }
        let label = Some(resources.name);
        let shader = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(self.source.as_str().into()),
        });
        let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label,
            layout: None,
            module: &shader,
            entry_point: Some(&self.entry),
            compilation_options: Default::default(),
            cache: None,
        });
        let entries = self
            .bindings
            .iter()
            .map(|&(binding, name)| {
                Ok::<_, String>(wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::Buffer(resources.storage_binding(name)?),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(CompiledKernel {
            pipeline,
            group,
            grid: self.grid,
        })
    }
}

struct FeatureBatch {
    tasks: Vec<usize>,
    kernels: Vec<CompiledKernel>,
}
struct PreparedFeature {
    device: wgpu::Device,
    buffers: Vec<Arc<wgpu::Buffer>>,
    batches: Vec<FeatureBatch>,
}

impl PreparedFeature {
    fn new(
        device: &wgpu::Device,
        graph: &RenderFeatureGraph,
        layout: &Layout,
        buffers: Vec<Arc<wgpu::Buffer>>,
    ) -> Result<Self, String> {
        let jobs = layout
            .order
            .iter()
            .filter_map(|&i| {
                graph.kernels.get(&i).map(|k| {
                    (
                        i,
                        k,
                        FeatureResources::storage(&graph.tasks[i], layout, &buffers),
                    )
                })
            })
            .collect::<Vec<_>>();
        let compile = |n: usize| {
            let (i, shader, resources) = jobs[n];
            Ok::<_, String>((i, shader.compile(device, resources)?))
        };
        #[cfg(not(target_family = "wasm"))]
        let programs = crate::rdg::prepare_parallel(jobs.len(), compile)?;
        #[cfg(target_family = "wasm")]
        let programs = (0..jobs.len())
            .map(compile)
            .collect::<Result<Vec<_>, _>>()?;
        let mut programs: BTreeMap<_, _> = programs.into_iter().collect();
        let mut batches: Vec<FeatureBatch> = Vec::new();
        let mut live = std::collections::BTreeSet::new();
        for &i in &layout.order {
            let task = &graph.tasks[i];
            if task.writes.is_empty() {
                break;
            }
            let kernel = programs.remove(&i);
            // All clears must precede a compute pass. If a later output
            // reuses even part of an earlier binding we cannot hoist that
            // clear, so end the pass before the alias changes owners.
            let extend = crate::rdg::adaptive()
                && kernel.is_some()
                && batches.last().is_some_and(|b| !b.kernels.is_empty())
                && task
                    .writes
                    .iter()
                    .all(|name| !live.contains(&layout.bindings[name]));
            if !extend {
                live.clear();
                batches.push(FeatureBatch {
                    tasks: Vec::new(),
                    kernels: Vec::new(),
                });
            }
            let group = batches
                .last_mut()
                .ok_or("missing feature recording group")?;
            group.tasks.push(i);
            if let Some(k) = kernel {
                group.kernels.push(k);
                for name in task.reads.iter().chain(&task.writes) {
                    live.insert(layout.bindings[name]);
                }
            }
        }
        Ok(Self {
            device: device.clone(),
            buffers,
            batches,
        })
    }
}

struct Plugin<P> {
    plugin: P,
    graph: RenderFeatureGraph,
    layout: Layout,
    resident: RefCell<Option<PreparedFeature>>,
}
impl<P: RenderFeaturePlugin> SceneRenderExtension for Plugin<P> {
    fn needs_depth(&self) -> bool {
        self.graph.depth
    }
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        self.plugin.captures()
    }
    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        crate::rdg::observe("plugin", &self.layout.plan);
        let mut cache = self
            .resident
            .try_borrow_mut()
            .map_err(|_| "recursive feature preparation")?;
        let device = ctx.device;
        if !device.features().contains(self.graph.required) {
            crate::feature_profile::decision("plugin", "missing device features");
            return Err("unsupported GPU feature requirements".into());
        }
        if cache.as_ref().is_none_or(|p| p.device != *device) {
            let limits = device.limits();
            if self.layout.sizes.iter().any(|&size| {
                size > limits
                    .max_buffer_size
                    .min(limits.max_storage_buffer_binding_size)
            }) {
                return Err("feature storage exceeds device limits".into());
            }
            let allocation = crate::feature_profile::begin("plugin storage");
            let (buffers, allocated) = ctx.targets.feature_buffers.allocate(device, &self.layout);
            *cache = Some(PreparedFeature::new(
                device,
                &self.graph,
                &self.layout,
                buffers,
            )?);
            if let Some(marker) = allocation {
                marker.finish("allocate", 0, allocated);
            }
        }
        let prepared = cache.as_ref().ok_or("missing feature buffers")?;
        for batch in &prepared.batches {
            for &i in &batch.tasks {
                let task = &self.graph.tasks[i];
                let resources = FeatureResources::storage(task, &self.layout, &prepared.buffers);
                for &name in &task.writes {
                    let target = resources.storage_binding(name)?;
                    ctx.encoder
                        .clear_buffer(target.buffer, 0, target.size.map(|v| v.get()));
                }
            }
            let task = &self.graph.tasks[batch.tasks[0]];
            if batch.kernels.is_empty() {
                let resources = FeatureResources::storage(task, &self.layout, &prepared.buffers);
                crate::feature_profile::record(task.name, "plugin prepare", || {
                    self.plugin.prepare(task.name, &mut ctx, resources)
                })?;
            } else {
                if crate::rdg::capturing() {
                    use crate::rdg::Access::{StorageRead, StorageWrite};
                    let mut first = std::collections::BTreeSet::new();
                    for &i in &batch.tasks {
                        let task = &self.graph.tasks[i];
                        let resources =
                            FeatureResources::storage(task, &self.layout, &prepared.buffers);
                        for (set, access) in
                            [(&task.reads, StorageRead), (&task.writes, StorageWrite)]
                        {
                            for &name in set {
                                // No output can reuse a live slot inside the group. A read
                                // of an earlier output stays local to this compute pass.
                                if first.insert(self.layout.bindings[name]) {
                                    let b = resources.storage_binding(name)?;
                                    let bytes = b.size.map_or_else(|| b.buffer.size(), |s| s.get());
                                    crate::rdg::compute_ranges([(b.buffer, 0..bytes, access)]);
                                }
                            }
                        }
                    }
                }
                crate::feature_profile::record(task.name, "plugin dispatch", || {
                    crate::rdg::dispatches(
                        ctx.encoder,
                        task.name,
                        batch.kernels.iter().map(|k| k.command()),
                    );
                });
                crate::rdg::event(|| {
                    serde_json::json!({"type":"batch","logical":batch.tasks.len(),"physical":1,"compute":1,
                    "passes":batch.tasks.iter().map(|&i|self.graph.tasks[i].name).collect::<Vec<_>>() })
                });
            }
        }
        Ok(())
    }
    fn render(&self, mut ctx: SceneExtensionRender<'_>) -> Result<(), String> {
        let cache = self
            .resident
            .try_borrow()
            .map_err(|_| "recursive feature recording")?;
        let prepared = cache.as_ref().ok_or("feature was not prepared")?;
        let buffers = &prepared.buffers;
        if prepared.device != *ctx.device {
            return Err("feature changed devices during recording".into());
        }
        for &i in &self.layout.order {
            let task = &self.graph.tasks[i];
            if task.writes.is_empty() {
                crate::feature_profile::record(task.name, "plugin color", || {
                    self.plugin.execute(
                        task.name,
                        &mut ctx,
                        FeatureResources::storage(task, &self.layout, buffers),
                    )
                })?;
            }
        }
        Ok(())
    }
}

/// A graph feature uses the same program objects, subresource checks and
/// in-encoder commands as a renderer pass. It never submits its own queue.
struct GraphPlugin<P> {
    label: String,
    plugin: P,
    program: crate::rdg::FeaturePasses,
    depth: bool,
    required: wgpu::Features,
    limit: Option<u64>,
    resident: RefCell<Option<(wgpu::Device, crate::rdg::OverlapArena)>>,
}
impl<P: RenderFeaturePlugin> SceneRenderExtension for GraphPlugin<P> {
    fn needs_depth(&self) -> bool {
        self.depth
    }
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        self.plugin.captures()
    }
    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        if !ctx.device.features().contains(self.required) {
            return Err("unsupported feature device requirements".into());
        }
        let mut cache = self
            .resident
            .try_borrow_mut()
            .map_err(|_| "recursive graph feature")?;
        let hit = cache.as_ref().is_some_and(|(d, _)| d == ctx.device);
        if !hit {
            *cache = Some((
                ctx.device.clone(),
                self.program.executor(ctx.device, ctx.queue, self.limit)?,
            ));
        }
        let (_, exec) = cache.as_mut().ok_or("missing feature program")?;
        self.program.release(exec);
        if let Err(error) = self.program.bind(exec, &ctx) {
            self.program.release(exec);
            return Err(error);
        }
        let plan = exec.arena().plan();
        let color = self.program.split(plan)?;
        crate::rdg::observe(&self.label, plan);
        crate::rdg::event(|| {
            serde_json::json!({"type":"feature_recording","scope":self.label,
            "prepared":color,"colors":plan.passes.len()-color,"cached":hit,
            "scratch_bytes":plan.allocated_bytes,"culled":plan.culled.len()})
        });
        // Native callbacks can reach arbitrary commands. A successful
        // program cannot grant motion across that side-effect boundary.
        crate::viewport_gpu_timing::deferred::cut(ctx.encoder);
        let result = plan.passes[..color]
            .iter()
            .enumerate()
            .try_for_each(|(pos, task)| {
                crate::feature_profile::record(&task.name, "feature graph", || {
                    if let Some(bindings) = exec.inline_pass(pos, ctx.encoder)? {
                        self.plugin.prepare(
                            &task.name,
                            &mut ctx,
                            FeatureResources::graph(&task.name, bindings, plan.allocated_bytes),
                        )?;
                    }
                    Ok::<_, String>(())
                })
            });
        crate::viewport_gpu_timing::deferred::cut(ctx.encoder);
        if result.is_err() {
            self.program.release(exec);
        }
        result
    }
    fn render(&self, mut ctx: SceneExtensionRender<'_>) -> Result<(), String> {
        let mut cache = self
            .resident
            .try_borrow_mut()
            .map_err(|_| "recursive graph color callback")?;
        let (_, exec) = cache
            .as_mut()
            .filter(|(d, _)| d == ctx.device)
            .ok_or("unprepared feature program")?;
        let plan = exec.arena().plan();
        let start = self.program.split(plan)?;
        crate::viewport_gpu_timing::deferred::cut(ctx.encoder);
        let result = plan
            .passes
            .iter()
            .enumerate()
            .skip(start)
            .try_for_each(|(pos, task)| {
                let bindings = exec
                    .inline_pass(pos, ctx.encoder)?
                    .ok_or("missing viewport color hook")?;
                crate::feature_profile::record(&task.name, "graph color", || {
                    self.plugin.execute(
                        &task.name,
                        &mut ctx,
                        FeatureResources::graph(&task.name, bindings, plan.allocated_bytes),
                    )
                })
            });
        crate::viewport_gpu_timing::deferred::cut(ctx.encoder);
        self.program.release(exec);
        result
    }
}

pub fn register_render_plugin(
    name: impl Into<String>,
    plugin: impl RenderFeaturePlugin,
) -> Result<SceneExtensionRegistration, String> {
    let mut graph = RenderFeatureGraph::default();
    plugin.declare(&mut graph)?;
    if let Some(program) = graph.passes.take() {
        graph.check_pass_mode()?;
        program.validate(plugin.captures(), graph.limit)?;
        let name = name.into();
        let label = format!("feature/{name}");
        return register_scene_extension(
            name,
            GraphPlugin {
                label,
                plugin,
                program,
                depth: graph.depth,
                required: graph.required,
                limit: graph.limit,
                resident: RefCell::default(),
            },
        );
    }
    if let Some(feature) = graph.feature.take() {
        if !graph.tasks.is_empty()
            || !graph.storage.is_empty()
            || !graph.required.is_empty()
            || graph.limit.is_some()
            || !plugin.captures().is_empty()
        {
            return Err("a declarative feature cannot also own native tasks or captures".into());
        }
        return crate::register_render_feature(name, feature);
    }
    let layout = graph.compile()?;
    register_scene_extension(
        name,
        Plugin {
            graph,
            layout,
            plugin,
            resident: RefCell::default(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "requires a graphics adapter"]
    fn feature_graph_shares_only_prepare_storage() -> Result<(), Box<dyn std::error::Error>> {
        let mut g = RenderFeatureGraph::default();
        g.storage("a", 16)?;
        g.storage("b", 16)?;
        g.prepare("init", &[], &["a"], 1)?;
        g.prepare("consume", &["a"], &["b"], 1)?;
        g.color("draw", &["b"], false)?;
        let l = g.compile()?;
        let renderer = pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let mut pool = Scratch::default();
        let (a, n) = pool.allocate(&renderer.device, &l);
        let (b, m) = pool.allocate(&renderer.device, &l);
        assert_eq!((n, m, pool.bytes()), (32, 16, 48));
        assert!(Arc::ptr_eq(&a[0], &b[0]));
        assert!(!Arc::ptr_eq(&a[1], &b[1]));
        drop((a, b));
        assert_eq!(pool.bytes(), 0);
        Ok(())
    }
    #[test]
    fn feature_graph_packing_preserves_color_callbacks_and_fits_budget() -> Result<(), String> {
        if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
            return Ok(());
        }
        let mut g = RenderFeatureGraph::default();
        for name in ["a", "b"] {
            g.storage(name, 4096)?;
        }
        for name in ["x", "y"] {
            g.storage(name, 16)?;
        }
        g.prepare("a-in", &[], &["a"], 1)?;
        g.prepare("b-in", &[], &["b"], 1)?;
        g.prepare("a-reduce", &["a"], &["x"], 1)?;
        g.prepare("b-reduce", &["b"], &["y"], 1)?;
        g.color("draw x", &["x"], false)?;
        g.color("draw y", &["y"], false)?;
        g.scratch_limit(4096 + 32);
        let layout = g.allocate((0..6).collect())?;
        assert_eq!(&layout.order[4..], &[4, 5]);
        assert_eq!(layout.bytes, 4096 + 32);
        assert_eq!(layout.plan.baseline_bytes, 8192 + 32);
        assert_eq!(layout.bindings["a"], layout.bindings["b"]);
        assert_ne!(layout.bindings["x"], layout.bindings["y"]);
        assert_eq!(g.compile()?.bytes, layout.bytes);
        g.scratch_limit(4096 + 28);
        assert!(g.compile().is_err());
        Ok(())
    }

    #[test]
    fn feature_graph_lifetimes_hazards_and_pruning() -> Result<(), String> {
        let mut g = RenderFeatureGraph::default();
        for n in ["a", "b", "c", "dead"] {
            g.storage(n, 16)?;
        }
        g.prepare("emit", &["b"], &["c"], 1)?;
        g.prepare("seed", &[], &["a"], 1)?;
        g.prepare("filter", &["a"], &["b"], 2)?;
        g.prepare("unused", &[], &["dead"], 100)?;
        g.color("draw", &["c"], true)?;
        // The export is an explicit task ID. A later unused declaration
        // remains in the SSA input, but cannot replace it as the root.
        g.storage("later", 4096)?;
        g.prepare("after draw", &[], &["later"], 500)?;
        let l = g.compile()?;
        assert!(!l.bindings.contains_key("later"));
        assert_eq!(l.order, [1, 2, 0, 4]);
        assert_eq!(l.bytes, 32);
        assert_eq!(l.bindings["a"], l.bindings["c"]);
        assert_ne!(l.bindings["a"], l.bindings["b"]);
        assert!(!l.shareable[l.bindings["c"]]);
        assert!(l.shareable[l.bindings["b"]]);
        g.scratch_limit(31);
        assert!(g.compile().is_err());
        g.scratch_limit(64);
        g.prepare("duplicate", &[], &["a"], 1)?;
        assert!(g.compile().is_err());
        let mut cycle = RenderFeatureGraph::default();
        cycle.storage("x", 4)?;
        cycle.prepare("self", &["x"], &["x"], 0)?;
        cycle.color("out", &["x"], false)?;
        assert!(cycle.compile().is_err());
        let mut disconnected = RenderFeatureGraph::default();
        disconnected.color("draw", &[], false)?;
        disconnected.storage("a", 16)?;
        disconnected.storage("b", 16)?;
        disconnected.prepare("broken one", &["b"], &["a"], 1)?;
        disconnected.prepare("broken two", &["a"], &["b"], 1)?;
        assert!(disconnected.compile().is_err());
        Ok(())
    }
}
