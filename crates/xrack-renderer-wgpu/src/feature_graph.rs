//! Private storage and ordered native hooks for a named render feature.
use crate::{
    SceneExtensionCaptureInput, SceneExtensionPrepare, SceneExtensionRegistration,
    SceneExtensionRender, SceneRenderExtension, register_scene_extension, render_graph::PassGraph,
};
use std::{cell::RefCell, collections::BTreeMap};

/// A producer may write only its declared scratch buffers and has no other
/// observable side effects. Color passes always execute in declaration order.
pub trait RenderFeaturePlugin: 'static {
    fn declare(&self, graph: &mut RenderFeatureGraph) -> Result<(), String>;
    fn prepare(
        &self,
        pass: &str,
        context: &mut SceneExtensionPrepare<'_>,
        resources: FeatureResources<'_>,
    ) -> Result<(), String>;
    fn execute(
        &self,
        pass: &str,
        context: &mut SceneExtensionRender<'_>,
        resources: FeatureResources<'_>,
    ) -> Result<(), String>;
    fn captures(&self) -> &'static [SceneExtensionCaptureInput] {
        &[]
    }
}

#[derive(Clone, Debug)]
struct Task {
    name: &'static str,
    reads: Vec<&'static str>,
    writes: Vec<&'static str>,
    weight: u32,
}

/// Each buffer has one producer. A color task consumes the resolved viewport
/// and may request sampled depth. Its output is the next task's color input.
#[derive(Default)]
pub struct RenderFeatureGraph {
    storage: BTreeMap<&'static str, u64>,
    tasks: Vec<Task>,
    depth: bool,
    required: wgpu::Features,
    limit: Option<u64>,
}

impl RenderFeatureGraph {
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
        self.tasks.push(Task {
            name,
            reads: reads.to_vec(),
            writes: writes.to_vec(),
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
            inputs.sort_by_key(|&j| std::cmp::Reverse(self.tasks[j].weight));
            inputs.dedup();
            graph.add(i, &inputs);
            edges.push(inputs);
        }
        let output = output.ok_or("a feature requires a color output")?;
        let phase = |i: usize| u8::from(self.tasks[i].writes.is_empty());
        let native = graph.order(&[output], phase)?;
        if native.len() < self.tasks.len() {
            graph.order(&(0..self.tasks.len()).collect::<Vec<_>>(), phase)?;
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
            && !matches!(
                crate::optimization::setting("XRACK_XRG_VIEW").as_deref(),
                Ok("rust" | "off")
            )
        {
            match self
                .lower(&native, &edges)
                .and_then(|order| self.allocate(order))
            {
                Ok(layout) => return Ok(layout),
                Err(error) => tracing::warn!(%error, "using native feature schedule"),
            }
        }
        self.allocate(native)
    }

    #[cfg(all(xrg_experiment, xrg_live))]
    fn lower(&self, native: &[usize], edges: &[Vec<usize>]) -> Result<Vec<usize>, String> {
        use xrg_plans::graph::{Backend, Op, RenderGraph};
        let mut graph = RenderGraph::default();
        let mut ids = BTreeMap::new();
        for &index in native {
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
        graph.output(ids[native.last().ok_or("missing feature output")?])?;
        let (plan, _) = graph.compile(Backend::Mlir, false)?;
        let mut seen = vec![false; self.tasks.len()];
        let mut order = Vec::new();
        let mut drawing = false;
        for id in plan.order {
            let &i = native.get(id.index()).ok_or("unknown feature task")?;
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
        if order.len() != native.len() {
            return Err("incomplete feature schedule".into());
        }
        Ok(order)
    }

    fn allocate(&self, order: Vec<usize>) -> Result<Layout, String> {
        let mut last = BTreeMap::new();
        for (i, &index) in order.iter().enumerate() {
            for &name in &self.tasks[index].reads {
                last.insert(name, i);
            }
        }
        let mut slots = Vec::<(u64, usize)>::new();
        let mut bindings = BTreeMap::new();
        let mut bytes = 0u64;
        for (i, &index) in order.iter().enumerate() {
            for &name in &self.tasks[index].writes {
                let size = self.storage[name];
                let end = last.get(name).copied().unwrap_or(i);
                let slot = match slots.iter().position(|&(n, until)| n == size && until < i) {
                    Some(slot) => {
                        slots[slot].1 = end;
                        slot
                    }
                    None => {
                        bytes = bytes
                            .checked_add(size)
                            .ok_or("feature scratch size overflow")?;
                        slots.push((size, end));
                        slots.len() - 1
                    }
                };
                bindings.insert(name, slot);
            }
        }
        if self.limit.is_some_and(|limit| bytes > limit) {
            return Err(format!("feature requires {bytes} bytes of live storage"));
        }
        Ok(Layout {
            order,
            bindings,
            sizes: slots.into_iter().map(|s| s.0).collect(),
            bytes,
        })
    }
}

struct Layout {
    order: Vec<usize>,
    bindings: BTreeMap<&'static str, usize>,
    sizes: Vec<u64>,
    bytes: u64,
}

/// Buffers are scoped to the task. Record writes with the supplied encoder.
/// Retaining a handle or using a queue write would bypass lifetime ordering.
#[derive(Clone, Copy)]
pub struct FeatureResources<'a> {
    task: &'a Task,
    layout: &'a Layout,
    buffers: &'a [wgpu::Buffer],
}
impl FeatureResources<'_> {
    pub fn buffer(&self, name: &str) -> Result<&wgpu::Buffer, String> {
        if !self.task.reads.contains(&name) && !self.task.writes.contains(&name) {
            return Err(format!(
                "undeclared access to {name:?} by {}",
                self.task.name
            ));
        }
        self.layout
            .bindings
            .get(name)
            .and_then(|&i| self.buffers.get(i))
            .ok_or_else(|| format!("unbound feature buffer {name:?}"))
    }
    pub fn scratch_bytes(&self) -> u64 {
        self.layout.bytes
    }
}

struct Plugin<P> {
    plugin: P,
    graph: RenderFeatureGraph,
    layout: Layout,
    resident: RefCell<Option<(wgpu::Device, Vec<wgpu::Buffer>)>>,
}
impl<P: RenderFeaturePlugin> SceneRenderExtension for Plugin<P> {
    fn needs_depth(&self) -> bool {
        self.graph.depth
    }
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        self.plugin.captures()
    }
    fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        let mut cache = self
            .resident
            .try_borrow_mut()
            .map_err(|_| "recursive feature preparation")?;
        let device = ctx.device;
        if !device.features().contains(self.graph.required) {
            crate::feature_profile::decision("plugin", "missing device features");
            return Err("unsupported GPU feature requirements".into());
        }
        if cache.as_ref().is_none_or(|(old, _)| old != device) {
            let limits = device.limits();
            if self.layout.sizes.iter().any(|&size| {
                size > limits
                    .max_buffer_size
                    .min(limits.max_storage_buffer_binding_size)
            }) {
                return Err("feature storage exceeds device limits".into());
            }
            let allocation = crate::feature_profile::begin("plugin storage");
            let buffers = self
                .layout
                .sizes
                .iter()
                .map(|&size| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("XRack render feature scratch"),
                        size,
                        mapped_at_creation: false,
                        usage: wgpu::BufferUsages::STORAGE
                            | wgpu::BufferUsages::COPY_DST
                            | wgpu::BufferUsages::COPY_SRC,
                    })
                })
                .collect();
            *cache = Some((device.clone(), buffers));
            if let Some(marker) = allocation {
                marker.finish("allocate", 0, self.layout.bytes);
            }
        }
        let (_, buffers) = cache.as_ref().ok_or("missing feature buffers")?;
        for &i in &self.layout.order {
            let task = &self.graph.tasks[i];
            if task.writes.is_empty() {
                break;
            }
            let resources = FeatureResources {
                task,
                layout: &self.layout,
                buffers,
            };
            for &output in &task.writes {
                ctx.encoder.clear_buffer(resources.buffer(output)?, 0, None);
            }
            crate::feature_profile::record(task.name, "plugin prepare", || {
                self.plugin.prepare(task.name, &mut ctx, resources)
            })?;
        }
        Ok(())
    }
    fn render(&self, mut ctx: SceneExtensionRender<'_>) -> Result<(), String> {
        let cache = self
            .resident
            .try_borrow()
            .map_err(|_| "recursive feature recording")?;
        let (device, buffers) = cache.as_ref().ok_or("feature was not prepared")?;
        if device != ctx.device {
            return Err("feature changed devices during recording".into());
        }
        for &i in &self.layout.order {
            let task = &self.graph.tasks[i];
            if task.writes.is_empty() {
                crate::feature_profile::record(task.name, "plugin color", || {
                    self.plugin.execute(
                        task.name,
                        &mut ctx,
                        FeatureResources {
                            task,
                            layout: &self.layout,
                            buffers,
                        },
                    )
                })?;
            }
        }
        Ok(())
    }
}

pub fn register_render_plugin(
    name: impl Into<String>,
    plugin: impl RenderFeaturePlugin,
) -> Result<SceneExtensionRegistration, String> {
    let mut graph = RenderFeatureGraph::default();
    plugin.declare(&mut graph)?;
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
        let l = g.compile()?;
        assert_eq!(l.order, [1, 2, 0, 4]);
        assert_eq!(l.bytes, 32);
        assert_eq!(l.bindings["a"], l.bindings["c"]);
        assert_ne!(l.bindings["a"], l.bindings["b"]);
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
        Ok(())
    }
}
