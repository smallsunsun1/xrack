//! Declarative native rendering groups and frame-local images for SceneView3D.
use crate::{gpu_world::TrianglePath, render_graph::PassGraph};
use std::{collections::BTreeMap, sync::Arc};
use xrack_runtime::{
    VecModel, Vector3D,
    scene_effect::{
        BufferInputDefinition, BufferSampling, Chain, MAX_BUFFERS, Pass, model_passes,
        needs_effect_clock, needs_surface,
    },
};

/// A fullscreen WGSL `scene_effect` with one named output. Names are local to
/// a feature. The default input is the incoming scene color.
#[derive(Clone, Debug)]
pub struct RenderFeaturePass {
    history: bool,
    name: String,
    shader: String,
    input: Option<String>,
    buffers: Vec<String>,
    scale: f64,
    parameters: [f32; 3],
    depth: bool,
}

impl RenderFeaturePass {
    pub fn new(name: impl Into<String>, shader: impl Into<String>) -> Self {
        Self {
            history: false,
            name: name.into(),
            shader: shader.into(),
            input: None,
            buffers: Vec::new(),
            scale: 1.,
            parameters: [0.; 3],
            depth: false,
        }
    }

    /// Read a local output through `scene_color(uv)`.
    pub fn input(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.input = (name != "original").then_some(name);
        self
    }

    /// Append a local output to the ordered `scene_buffer_color(slot, uv)` inputs.
    pub fn buffer(mut self, name: impl Into<String>) -> Self {
        self.buffers.push(name.into());
        self
    }

    /// Request the viewport's sampled depth. Depth reads inhibit image fusion.
    pub fn with_depth(mut self) -> Self {
        self.depth = true;
        self
    }

    /// Append this pass's previous successful output as its last sampled
    /// buffer. Test scene_has_buffer before reading a cold history.
    pub fn with_history(mut self) -> Self {
        self.history = true;
        self
    }

    /// Scale relative to the viewport in the range 0.25 through 1.
    pub fn scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    pub fn parameters(mut self, parameters: [f32; 3]) -> Self {
        self.parameters = parameters;
        self
    }

    fn prepare(self) -> Result<Pass, String> {
        if !(0.25..=1.).contains(&self.scale) || !self.parameters.iter().all(|v| v.is_finite()) {
            return Err("invalid scale or non-finite parameters".into());
        }
        if self.buffers.len() + usize::from(self.history) > MAX_BUFFERS {
            return Err(format!("too many texture inputs (limit {MAX_BUFFERS})"));
        }
        let (source, fields) = xrack_assets::scene_effect::prepare_scene_effect(&self.shader)?;
        if !fields.is_empty() || needs_effect_clock(&source) || needs_surface(&source) {
            return Err("use scene-effects for custom uniforms, clocks or surface data".into());
        }
        let [x, y, z] = self.parameters.map(f64::from);
        let pass = Pass::new(
            source.to_string(),
            1.,
            self.depth,
            self.scale,
            Vector3D::new(x, y, z),
        )
        .ok_or("invalid scene effect")?;
        let mut buffers: Vec<_> = self
            .buffers
            .into_iter()
            .map(|name| {
                BufferInputDefinition {
                    name,
                    previous_frame: false,
                    texture: "",
                    data: None,
                    item: "",
                    capture: "",
                    attachment: Default::default(),
                    color_space: "",
                    enabled: true,
                    sampling: BufferSampling::DEFAULT,
                }
                .prepare(|_| None)
            })
            .collect();
        if self.history {
            buffers.push(
                BufferInputDefinition {
                    name: self.name.clone(),
                    previous_frame: true,
                    texture: "",
                    data: None,
                    item: "",
                    capture: "",
                    attachment: Default::default(),
                    color_space: "",
                    enabled: true,
                    sampling: BufferSampling::DEFAULT,
                }
                .prepare(|_| None),
            );
        }
        // The runtime resolves a nonempty, unbound primary input to the
        // original image. The empty string has different semantics (previous).
        Ok(pass.with_history(self.history).with_buffers(
            self.name,
            self.input.unwrap_or_else(|| "original".into()),
            buffers,
        ))
    }
}

/// A native group or an immutable image graph for a primary viewport.
/// Named groups override only their own switches in `render-extensions`
/// order. Other settings still come from the viewport and its materials.
#[derive(Clone, Debug)]
pub struct RenderFeature(Kind);

#[derive(Clone, Debug)]
enum Kind {
    Images(Arc<Chain>),
    Compiled(Arc<Chain>, CompiledEffects),
    Shadows(bool),
    AmbientOcclusion(bool),
    GlobalIllumination(bool),
    VoxelGi(bool),
    RayTracing(bool),
    VolumetricFog(bool),
    Bloom(bool),
    Reconstruction(crate::RenderQuality),
    Geometry {
        path: TrianglePath,
        depth_prepass: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledEffects {
    pub runs: Arc<[CompiledRun]>,
    pub metal: bool,
}

#[derive(Debug)]
pub(crate) struct CompiledRun {
    pub first: usize,
    pub count: usize,
    pub wgsl: Arc<str>,
    pub group: Option<[u32; 2]>,
    pub alternate: Option<Box<CompiledRun>>,
    pub compact: Option<Box<CompiledRun>>,
    pub fingerprint: u64,
    pub shared: u32,
    pub replay: usize,
    guards: Vec<Option<[f32; 2]>>,
}

impl CompiledRun {
    pub(crate) fn variants(&self) -> [Option<&Self>; 3] {
        [
            Some(self),
            self.alternate.as_deref(),
            self.compact.as_deref(),
        ]
    }

    pub(crate) fn matches(&self, chain: &Chain) -> bool {
        let Some(passes) = chain.passes().get(self.first..self.first + self.count) else {
            return false;
        };
        self.guards.len() == passes.len()
            && self.guards.iter().zip(passes).all(|(xy, p)| {
                p.strength == 1.
                    && xy.is_none_or(|guard| guard == [p.parameters[0], p.parameters[1]])
            })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NativeGroups {
    shadows: Option<bool>,
    ao: Option<bool>,
    gi: Option<bool>,
    pub voxel_gi: Option<bool>,
    pub ray_tracing: Option<bool>,
    pub fog: Option<bool>,
    pub bloom: Option<bool>,
    pub reconstruction: Option<crate::RenderQuality>,
    geometry: Option<(TrianglePath, bool)>,
}

impl NativeGroups {
    pub fn select(&mut self, feature: &RenderFeature) {
        match feature.0 {
            Kind::Shadows(enabled) => self.shadows = Some(enabled),
            Kind::AmbientOcclusion(enabled) => self.ao = Some(enabled),
            Kind::GlobalIllumination(enabled) => self.gi = Some(enabled),
            Kind::VoxelGi(enabled) => self.voxel_gi = Some(enabled),
            Kind::RayTracing(enabled) => self.ray_tracing = Some(enabled),
            Kind::VolumetricFog(enabled) => self.fog = Some(enabled),
            Kind::Bloom(enabled) => self.bloom = Some(enabled),
            Kind::Reconstruction(quality) => self.reconstruction = Some(quality),
            Kind::Geometry {
                path,
                depth_prepass,
            } => self.geometry = Some((path, depth_prepass)),
            Kind::Images(_) | Kind::Compiled(_, _) => {}
        }
    }

    pub fn selected(self) -> bool {
        self != Self::default()
    }

    pub fn geometry_path(self) -> Option<TrianglePath> {
        self.geometry.map(|(path, _)| path)
    }

    /// Resolve before visibility, shadow fitting and attachment selection.
    /// Every existing consumer sees the same per-draw values, including
    /// fallback paths. Never publish these overrides to the UI snapshot.
    pub fn project(self, node: &xrack_runtime::Node) -> Option<xrack_runtime::Node> {
        if !self.selected() {
            return None;
        }
        let mut changes = [
            ("shadows", self.shadows),
            ("ambient-occlusion", self.ao),
            ("screen-space-global-illumination", self.gi),
            ("bloom", self.bloom),
            ("ray-tracing", self.ray_tracing),
            ("depth-prepass", self.geometry.map(|(_, depth)| depth)),
        ]
        .into_iter()
        .filter_map(|(name, requested)| {
            let value = requested?;
            // Ray tracing can be inherited from the device when absent.
            (node.boolean(name, name == "ray-tracing" && !value) != value)
                .then_some((name, xrack_runtime::Value::Bool(value)))
        })
        .peekable();
        changes.peek()?;
        let mut projected = node.clone();
        projected.set_properties(changes);
        Some(projected)
    }
}

impl RenderFeature {
    /// Enable or disable native shadow maps, retaining light-specific settings.
    pub fn shadows(enabled: bool) -> Self {
        Self(Kind::Shadows(enabled))
    }

    /// Request the native depth, AO evaluation and optional softening passes.
    pub fn ambient_occlusion(enabled: bool) -> Self {
        Self(Kind::AmbientOcclusion(enabled))
    }

    /// Request screen-space GI. The viewport controls rays, bounce and occlusion.
    pub fn global_illumination(enabled: bool) -> Self {
        Self(Kind::GlobalIllumination(enabled))
    }

    /// Select indirect radiance in resident world batches. Occupancy, direct
    /// shadows and particle collisions remain available when GI is disabled.
    pub fn voxel_gi(enabled: bool) -> Self {
        Self(Kind::VoxelGi(enabled))
    }

    /// Use the device's configured ray backend and authored ray settings.
    pub fn ray_tracing(enabled: bool) -> Self {
        Self(Kind::RayTracing(enabled))
    }

    /// Include the view's existing fog volumes, preserving their light and noise settings.
    pub fn volumetric_fog(enabled: bool) -> Self {
        Self(Kind::VolumetricFog(enabled))
    }

    pub fn bloom(enabled: bool) -> Self {
        Self(Kind::Bloom(enabled))
    }

    /// Choose a per-view reconstruction preset. Native disables reconstruction.
    /// Auto follows the renderer's current adaptive controller.
    pub fn temporal_reconstruction(quality: crate::RenderQuality) -> Self {
        Self(Kind::Reconstruction(quality))
    }

    pub(crate) fn cacheable(&self) -> bool {
        !matches!(self.0, Kind::RayTracing(true) | Kind::Reconstruction(_))
            && self
                .image_chain()
                .is_none_or(|c| c.history_writers().is_empty())
    }

    pub(crate) fn ao_request(&self) -> Option<bool> {
        match self.0 {
            Kind::AmbientOcclusion(enabled) => Some(enabled),
            _ => None,
        }
    }

    /// Select triangle visibility and the viewport depth prepass. Ineligible
    /// geometry retains hardware draws. Material depth requirements still apply.
    pub fn geometry_group(path: TrianglePath, depth_prepass: bool) -> Self {
        Self(Kind::Geometry {
            path,
            depth_prepass,
        })
    }

    pub(crate) fn image_chain(&self) -> Option<&Arc<Chain>> {
        match &self.0 {
            Kind::Images(chain) | Kind::Compiled(chain, _) => Some(chain),
            _ => None,
        }
    }

    pub(crate) fn compiled(&self) -> Option<&CompiledEffects> {
        match &self.0 {
            Kind::Compiled(_, program) => Some(program),
            _ => None,
        }
    }

    // The package and the fallback must describe exactly the same uniform slice.
    fn compiled_run(
        source: &str,
        first: usize,
        count: usize,
        compute: bool,
    ) -> Result<CompiledRun, String> {
        use wgpu::naga::{ShaderStage, TypeInner};
        if !(2..=(16384 - 48) / 16).contains(&count) {
            return Err("invalid compiled effect uniform count".into());
        }
        let module =
            wgpu::naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
        // The portable store path uses quantizeToF16 for RGBA16Float writes.
        // This operation takes and returns f32, including on devices that
        // do not expose native f16 arithmetic to authored shaders.
        let info = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .map_err(|e| e.emit_to_string(source))?;
        let raster = [
            (ShaderStage::Vertex, "xr_effect_vertex"),
            (ShaderStage::Fragment, "xr_effect_fragment"),
        ];
        let compute_entry = [(ShaderStage::Compute, "xrs_neighborhood")];
        let entries = if compute {
            &compute_entry[..]
        } else {
            &raster[..]
        };
        if module.entry_points.len() != entries.len()
            || !entries.iter().all(|&(stage, name)| {
                module
                    .entry_points
                    .iter()
                    .any(|entry| entry.stage == stage && entry.name == name)
            })
        {
            return Err("invalid compiled effect entry points".into());
        }
        let mut shared = 0u32;
        let mut bindings = 0u32;
        let mut used = 0;
        for (id, var) in module.global_variables.iter() {
            if var.space == wgpu::naga::AddressSpace::WorkGroup {
                // XRS emits only fixed arrays of vec4<f32> for shared tiles.
                // Derive the budget from the validated module itself.
                let TypeInner::Array {
                    size: wgpu::naga::ArraySize::Constant(n),
                    stride: 16,
                    ..
                } = module.types[var.ty].inner
                else {
                    return Err("invalid workgroup storage in offline effect".into());
                };
                shared = shared
                    .checked_add(n.get().checked_mul(16).ok_or("tile size overflow")?)
                    .ok_or("tile allocation overflow")?;
            }
            let Some(binding) = &var.binding else {
                continue;
            };
            if binding.group != 0 || binding.binding > 4 || bindings & (1 << binding.binding) != 0 {
                return Err("invalid compiled effect binding".into());
            }
            bindings |= 1 << binding.binding;
            if compute && !info.get_entry_point(0)[id].is_empty() {
                used |= 1 << binding.binding;
            }
            if binding.binding == 0 || binding.binding == 3 {
                use wgpu::naga::{
                    ImageClass, ImageDimension, ScalarKind, StorageAccess, StorageFormat,
                };
                let class = if binding.binding == 0 {
                    ImageClass::Sampled {
                        kind: ScalarKind::Float,
                        multi: false,
                    }
                } else {
                    ImageClass::Storage {
                        format: StorageFormat::Rgba16Float,
                        access: StorageAccess::STORE,
                    }
                };
                if module.types[var.ty].inner
                    != (TypeInner::Image {
                        dim: ImageDimension::D2,
                        arrayed: false,
                        class,
                    })
                {
                    return Err("invalid compiled effect texture".into());
                }
            }
            if binding.binding == 2 {
                let TypeInner::Struct { members, span } = &module.types[var.ty].inner else {
                    return Err("expected an effect uniform block".into());
                };
                if var.space != wgpu::naga::AddressSpace::Uniform
                    || *span as usize != 48 + count * 16
                    || members.len() != 9 + count
                    || members[9..]
                        .iter()
                        .enumerate()
                        .any(|(i, m)| m.offset as usize != 48 + 16 * i)
                {
                    return Err("compiled shader disagrees with the stage parameter layout".into());
                }
            }
        }
        if bindings != (if compute { 0b1_1111 } else { 0b1_0111 }) || (compute && used != 0b1101) {
            return Err("missing compiled effect binding".into());
        }
        let group = if compute {
            let entry = &module.entry_points[0];
            let [x, y, z] = entry.workgroup_size;
            if x == 0 || y == 0 || z != 1 || entry.workgroup_size_overrides.is_some() {
                return Err("invalid neighborhood workgroup".into());
            }
            Some([x, y])
        } else {
            None
        };
        use std::hash::{Hash, Hasher};
        let mut digest = std::hash::DefaultHasher::new();
        source.hash(&mut digest);
        Ok(CompiledRun {
            alternate: None,
            compact: None,
            fingerprint: digest.finish(),
            shared,
            replay: 0,
            guards: Vec::new(),
            first,
            count,
            wgsl: source.into(),
            group,
        })
    }

    /// Load an offline chain. Parameters are in source order. Each optimized
    /// range requires unit strength and its proven sampling offsets.
    pub fn from_compiled_effects(package: &str, parameters: &[[f32; 3]]) -> Result<Self, String> {
        let data: serde_json::Value = serde_json::from_str(package).map_err(|e| e.to_string())?;
        if data["format"] != "xrack.effects.v2" {
            return Err("expected xrack.effects.v2, rebuild with xrs-shader".into());
        }
        let metal = data["metal"]
            .as_bool()
            .ok_or("missing target rounding mode")?;
        let stages = data["stages"].as_array().ok_or("missing effect stages")?;
        if stages.is_empty() || stages.len() != parameters.len() {
            return Err("expected one parameter vector per shader".into());
        }
        let mut runs = Vec::new();
        let mut next = 0;
        for run in data["runs"].as_array().ok_or("missing compiled ranges")? {
            let index = |key: &str| {
                run[key]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("invalid compiled range")
            };
            let first = index("first")?;
            let count = index("count")?;
            if first < next || first > stages.len() || count > stages.len() - first {
                return Err("overlapping or out-of-bounds compiled range".into());
            }
            next = first + count;
            let compute = match run["engine"].as_str() {
                Some("compute") => true,
                Some("raster") => false,
                _ => return Err("unknown compiled effect engine".into()),
            };
            if run["unit_strength"].as_bool() != Some(true) {
                return Err("expected a unit-strength effect range".into());
            }
            let source = run["wgsl"].as_str().ok_or("missing compiled shader")?;
            let mut compiled = Self::compiled_run(source, first, count, compute)?;
            let tile = |alt: &serde_json::Value| -> Result<Box<CompiledRun>, String> {
                if alt["engine"] != "compute" {
                    return Err("invalid alternate engine".into());
                }
                let mut variant = Self::compiled_run(
                    alt["wgsl"].as_str().ok_or("missing compute variant")?,
                    first,
                    count,
                    true,
                )?;
                if alt["shared"].as_u64() != Some(u64::from(variant.shared)) {
                    return Err("inconsistent tile allocation".into());
                }
                variant.replay = alt["replay"]
                    .as_u64()
                    .and_then(|x| usize::try_from(x).ok())
                    .ok_or("invalid replay estimate")?;
                Ok(Box::new(variant))
            };
            if let Some(alt) = run.get("alternate") {
                if compute {
                    return Err("unexpected second primary compute program".into());
                }
                compiled.alternate = Some(tile(alt)?);
            }
            if let Some(small) = run.get("compact") {
                let small = tile(small)?;
                let large = compiled.alternate.as_deref().unwrap_or(&compiled);
                if large.group.is_none()
                    || large.group == small.group
                    || small.shared >= large.shared
                {
                    return Err("compact kernel must use a smaller shared tile".into());
                }
                compiled.compact = Some(small);
            }
            let guards: Vec<Option<[f32; 2]>> =
                serde_json::from_value(run["xy"].clone()).map_err(|e| e.to_string())?;
            if guards.len() != count {
                return Err("invalid effect offset guards".into());
            }
            compiled.guards = guards;
            runs.push(compiled);
        }
        let mut passes = Vec::with_capacity(stages.len());
        for (i, (stage, &params)) in stages.iter().zip(parameters).enumerate() {
            let shader = stage.as_str().ok_or("invalid fallback effect source")?;
            // Empty input means the previous actual output, including the
            // tail of a compiled range. No named intermediate needs pinning.
            let pass = RenderFeaturePass::new(i.to_string(), shader)
                .input("")
                .parameters(params)
                .prepare()?;
            passes.push(pass);
        }
        Ok(Self(Kind::Compiled(
            model_passes(VecModel::from(passes), Some),
            CompiledEffects {
                runs: runs.into(),
                metal,
            },
        )))
    }

    /// Validate all declarations, then keep only producers of `output`.
    /// The name `original` is reserved for the incoming scene color.
    pub fn new(
        output: &str,
        passes: impl IntoIterator<Item = RenderFeaturePass>,
    ) -> Result<Self, String> {
        let passes: Vec<_> = passes.into_iter().collect();
        let mut producers = BTreeMap::new();
        for (index, pass) in passes.iter().enumerate() {
            if pass.name.trim().is_empty() || pass.name == "original" {
                return Err(format!("invalid feature output {:?}", pass.name));
            }
            if producers.insert(pass.name.as_str(), index).is_some() {
                return Err(format!("duplicate feature output {:?}", pass.name));
            }
        }
        let root = *producers
            .get(output)
            .ok_or_else(|| format!("missing feature output {output:?}"))?;
        let mut graph = PassGraph::default();
        for (index, pass) in passes.iter().enumerate() {
            let deps = pass
                .input
                .iter()
                .chain(&pass.buffers)
                .map(|name| {
                    producers.get(name.as_str()).copied().ok_or_else(|| {
                        format!("feature pass {:?} reads missing output {name:?}", pass.name)
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            graph.add(index, &deps);
        }
        let order = graph.order(&[root], |_| 0)?;
        if order.len() != passes.len() {
            graph.order(&(0..passes.len()).collect::<Vec<_>>(), |_| 0)?;
        }
        let mut prepared = Vec::with_capacity(passes.len());
        for pass in passes {
            let name = pass.name.clone();
            prepared.push(Some(
                pass.prepare()
                    .map_err(|e| format!("feature pass {name:?}: {e}"))?,
            ));
        }
        let live = order
            .into_iter()
            .map(|i| prepared[i].take().ok_or("duplicate feature pass"))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self(Kind::Images(model_passes(VecModel::from(live), Some))))
    }

    /// Change live passes in execution order without re-parsing the package.
    /// A changed sampling footprint can be recompiled by the live planner.
    pub fn with_parameters(&self, parameters: &[[f32; 3]]) -> Result<Self, String> {
        let chain = self
            .image_chain()
            .ok_or("parameters require an image feature")?;
        if parameters.len() != chain.passes().len()
            || parameters.iter().flatten().any(|v| !v.is_finite())
        {
            return Err("expected finite parameters for each live stage".into());
        }
        let passes: Vec<_> = chain
            .passes()
            .iter()
            .cloned()
            .zip(parameters)
            .map(|(mut p, &value)| {
                p.parameters = value;
                p
            })
            .collect();
        let chain = model_passes(VecModel::from(passes), Some);
        Ok(Self(match self.compiled() {
            Some(program) => Kind::Compiled(chain, program.clone()),
            None => Kind::Images(chain),
        }))
    }

    /// Submit compatible full-resolution effects as a single live graph.
    /// Original sources also allow re-linking independently compiled packages.
    pub fn compose(features: &[Self]) -> Result<Self, String> {
        if features.is_empty() || !features.iter().all(joinable_images) {
            return Err("composition requires compatible full-resolution color passes".into());
        }
        let entries: Vec<_> = features
            .iter()
            .enumerate()
            .map(|(i, f)| ("", i as u64, f))
            .collect();
        join_images(&entries).ok_or_else(|| "unresolved image inputs".into())
    }

    /// Live image passes before optimization. Native groups return zero
    /// because their work depends on the camera, visible objects and caches.
    pub fn pass_count(&self) -> usize {
        self.image_chain().map_or(0, |chain| chain.passes().len())
    }
}

#[derive(Clone)]
pub(crate) struct ImageBatch {
    pub revision: u64,
    pub names: Arc<str>,
    pub feature: RenderFeature,
}

// A chain-local original is observable independently of the primary input.
// Preserve this boundary, depth and vertex contracts, and differing grids.
fn can_join(feature: &RenderFeature) -> bool {
    feature.compiled().is_none() && joinable_images(feature)
}
fn joinable_images(feature: &RenderFeature) -> bool {
    feature.image_chain().is_some_and(|chain| {
        if !chain.history_writers().is_empty() {
            return false;
        }
        chain.passes().iter().all(|p| {
            p.scale == 1.
                && !p.depth
                && !p.source.contains("scene_original_color")
                && !p.source.contains("xr_effect_original")
                && !xrack_runtime::scene_effect::needs_effect_camera(&p.source)
                && !xrack_runtime::scene_effect::has_effect_vertex(&p.source)
        })
    })
}

fn join_images(features: &[(&str, u64, &RenderFeature)]) -> Option<RenderFeature> {
    use xrack_runtime::scene_effect::{BufferSource, Input};
    let mut passes = Vec::new();
    for &(_, _, feature) in features {
        let chain = feature.image_chain()?;
        let base = passes.len();
        for (i, pass) in chain.passes().iter().enumerate() {
            let route = chain.route(i);
            let input = match route.map_or(Input::Previous, |r| r.input) {
                Input::Previous => (base + i).checked_sub(1),
                Input::Original => base.checked_sub(1),
                Input::Named(j) => Some(base + j),
            }
            .map_or_else(|| "original".to_owned(), |j| j.to_string());
            let mut buffers = Vec::with_capacity(route.map_or(0, |r| r.buffers.len()));
            for binding in route.into_iter().flat_map(|r| &r.buffers) {
                let Some(BufferSource::Current(j)) = binding.source.as_ref() else {
                    return None;
                };
                buffers.push(
                    BufferInputDefinition {
                        name: (base + j).to_string(),
                        previous_frame: false,
                        texture: "",
                        data: None,
                        item: "",
                        capture: "",
                        attachment: Default::default(),
                        color_space: "",
                        enabled: true,
                        sampling: binding.sampling,
                    }
                    .prepare(|_| None),
                );
            }
            passes.push(
                pass.clone()
                    .with_buffers((base + i).to_string(), input, buffers),
            );
        }
    }
    Some(RenderFeature(Kind::Images(model_passes(
        VecModel::from(passes),
        Some,
    ))))
}

type ImageCache = std::collections::VecDeque<(Vec<u64>, Vec<ImageBatch>)>;
thread_local! {
    static IMAGES: std::cell::RefCell<ImageCache> = const { std::cell::RefCell::new(ImageCache::new()) };
}

pub(crate) fn retire_image_plans(revision: u64) {
    let _ = IMAGES.try_with(|cache| {
        cache
            .borrow_mut()
            .retain(|(key, _)| !key.contains(&revision))
    });
}

/// Rebase image indices once per ordered set of registration revisions.
/// The compiler still proves shader compatibility before it fuses draws.
pub(crate) fn image_batches(features: &[(&str, u64, &RenderFeature)]) -> Vec<ImageBatch> {
    if features.is_empty() {
        return Vec::new();
    }
    IMAGES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, result)) = cache
            .iter()
            .find(|(key, _)| key.iter().copied().eq(features.iter().map(|f| f.1)))
        {
            return result.clone();
        }
        let mut result = Vec::new();
        let mut rest = features;
        while !rest.is_empty() {
            let count = rest.iter().take_while(|f| can_join(f.2)).count();
            if count > 1
                && let Some(feature) = join_images(&rest[..count])
            {
                let names = rest[..count]
                    .iter()
                    .map(|f| f.0)
                    .collect::<Vec<_>>()
                    .join(" + ");
                result.push(ImageBatch {
                    revision: rest[0].1,
                    names: names.into(),
                    feature,
                });
                rest = &rest[count..];
            } else {
                result.push(ImageBatch {
                    revision: rest[0].1,
                    names: rest[0].0.into(),
                    feature: rest[0].2.clone(),
                });
                rest = &rest[1..];
            }
        }
        cache.truncate(15);
        cache.push_front((features.iter().map(|f| f.1).collect(), result.clone()));
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneRenderExtension, register_render_feature, register_scene_extension};
    use xrack_runtime::scene_effect::{BufferSource, Input};

    const GAIN: &str = "fn scene_effect(uv: vec2f) -> vec4f {
        let c = scene_color(uv);
        return vec4f(c.rgb * scene_effect_parameters(), c.a);
    }";
    const JOIN: &str = "fn scene_effect(uv: vec2f) -> vec4f {
        return 0.5 * (scene_color(uv) + scene_buffer_color(0u, uv));
    }";

    fn gain(name: &str) -> RenderFeaturePass {
        RenderFeaturePass::new(name, GAIN).parameters([0.5, 1., 1.])
    }

    #[test]
    fn render_feature_rejects_stale_packages_and_missing_strength_proofs() {
        let parameters = [[1.; 3]; 2];
        let mut package = serde_json::json!({
            "format":"xrack.point-effects.v1", "metal":false, "stages":[GAIN, GAIN],
            "runs":[{"first":0, "count":2, "engine":"raster"}]
        });
        let load = |p: &serde_json::Value| {
            RenderFeature::from_compiled_effects(&p.to_string(), &parameters).err()
        };
        assert!(load(&package).is_some_and(|e| e.contains("xrack.effects.v2")));
        package["format"] = "xrack.effects.v2".into();
        assert!(load(&package).is_some_and(|e| e.contains("unit-strength")));
        package["runs"][0]["unit_strength"] = false.into();
        assert!(load(&package).is_some_and(|e| e.contains("unit-strength")));
    }

    #[test]
    fn render_feature_declarative_plugin_and_parameter_contract() -> Result<(), String> {
        struct Grade;
        impl crate::RenderFeaturePlugin for Grade {
            fn declare(&self, g: &mut crate::RenderFeatureGraph) -> Result<(), String> {
                g.images("out", [gain("out")])
            }
        }
        let registration = crate::register_render_plugin("test/declarative", Grade)?;
        assert_eq!(registration.name(), "test/declarative");
        let a = RenderFeature::new("out", [gain("out")])?;
        let b = a.with_parameters(&[[0.1, 0.2, 0.3]])?;
        assert_eq!(RenderFeature::compose(&[a.clone(), b])?.pass_count(), 2);
        assert!(a.with_parameters(&[[f32::NAN; 3]]).is_err());
        let temporal = RenderFeature::new("out", [gain("out").with_history()])?;
        assert!(!temporal.cacheable());
        assert_eq!(temporal.image_chain().unwrap().history_writers(), &[0]);
        assert!(RenderFeature::compose(&[a, temporal]).is_err());
        Ok(())
    }

    #[test]
    fn resolve_named_images_and_prune_unreachable_work() -> Result<(), String> {
        let feature = RenderFeature::new(
            "out",
            [
                RenderFeaturePass::new("out", JOIN)
                    .input("red")
                    .buffer("green")
                    .buffer("green"),
                gain("unused").with_depth(),
                gain("green").scale(0.5),
                gain("red").input("original"),
            ],
        )?;
        assert_eq!(feature.pass_count(), 3);
        let chain = feature.image_chain().unwrap();
        assert!(chain.passes().iter().all(|p| !p.depth));
        assert_eq!(chain.passes()[1].scale, 0.5);
        assert_eq!(chain.route(0).unwrap().input, Input::Original);
        assert_eq!(chain.route(1).unwrap().input, Input::Original);
        let join = chain.route(2).unwrap();
        assert_eq!(join.input, Input::Named(0));
        assert_eq!(join.buffers.len(), 2);
        assert!(
            join.buffers
                .iter()
                .all(|b| b.source == Some(BufferSource::Current(1)))
        );
        Ok(())
    }

    #[test]
    fn reject_invalid_graphs_before_any_registration() {
        for passes in [
            vec![gain("other")],
            vec![gain("out"), gain("out")],
            vec![gain("out").input("unknown")],
            vec![gain("out").buffer("unknown")],
            vec![gain("out").input("b"), gain("b").buffer("out")],
            vec![gain("out"), gain("unused").input("unused")],
            vec![gain("out").scale(f64::NAN)],
            vec![RenderFeaturePass::new("out", "invalid WGSL")],
        ] {
            assert!(RenderFeature::new("out", passes).is_err());
        }
    }

    #[test]
    fn registration_shares_the_namespace_and_releases_on_drop() -> Result<(), String> {
        struct Callback;
        impl SceneRenderExtension for Callback {}
        let feature = RenderFeature::new("out", [gain("out")])?;
        let handle = register_render_feature("test/feature", feature.clone())?;
        assert!(register_scene_extension(handle.name(), Callback).is_err());
        drop(handle);
        let native = register_scene_extension("test/feature", Callback)?;
        assert!(register_render_feature(native.name(), feature).is_err());
        Ok(())
    }

    #[test]
    fn render_feature_image_boundaries_and_names_are_local() -> Result<(), String> {
        let first = RenderFeature::new("out", [gain("out")])?;
        let second = RenderFeature::new(
            "out",
            [
                gain("a"),
                gain("b"),
                RenderFeaturePass::new("out", JOIN).input("a").buffer("b"),
            ],
        )?;
        let joined = join_images(&[("left", 1, &first), ("right", 2, &second)]).unwrap();
        let batches = || image_batches(&[("left", 101, &first), ("right", 102, &second)]);
        let initial = batches()[0].feature.image_chain().unwrap().clone();
        retire_image_plans(103);
        assert!(Arc::ptr_eq(
            &initial,
            batches()[0].feature.image_chain().unwrap()
        ));
        retire_image_plans(101);
        assert!(!Arc::ptr_eq(
            &initial,
            batches()[0].feature.image_chain().unwrap()
        ));
        let c = joined.image_chain().unwrap();
        assert_eq!(c.passes().len(), 4);
        assert_eq!(c.route(1).unwrap().input, Input::Named(0));
        assert_eq!(c.route(2).unwrap().input, Input::Named(0));
        assert_eq!(
            c.route(3).unwrap().buffers[0].source,
            Some(BufferSource::Current(2))
        );
        let original = RenderFeature::new(
            "out",
            [RenderFeaturePass::new(
                "out",
                "fn scene_effect(uv: vec2f) -> vec4f { return scene_original_color(uv); }",
            )],
        )?;
        assert!(!can_join(&original));
        assert!(!can_join(&RenderFeature::new(
            "a",
            [gain("a").with_depth()]
        )?));
        assert!(!can_join(&RenderFeature::new("a", [gain("a").scale(0.5)])?));
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn render_feature_temporal_output_survives_only_consecutive_submissions()
    -> Result<(), Box<dyn std::error::Error>> {
        use xrack_runtime::{Length, Node, Value};
        let mut renderer = pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let source = "fn scene_effect(uv:vec2f)->vec4f {
            if scene_has_buffer(0u) { return scene_buffer_color(0u,uv).grba; }
            return vec4f(1.,0.,0.,1.);
        }";
        let feature = RenderFeature::new(
            "history",
            [RenderFeaturePass::new("history", source).with_history()],
        )?;
        let _handle = register_render_feature("test/history", feature)?;
        let mut root = Node::new("Window", None);
        let mut node = Node::new("SceneView3D", Some("temporal"));
        node.properties.insert("width", Length(64.).into());
        node.properties.insert("height", Length(64.).into());
        root.children.push(node);
        let mut shot = |active: bool| -> Result<_, Box<dyn std::error::Error>> {
            root.children[0].set_property(
                "render-extensions",
                Value::StringList(if active {
                    vec!["test/history".into()]
                } else {
                    vec![]
                }),
            );
            Ok(renderer
                .snapshot(&root, 64, 64, 1., &Default::default())?
                .rgba)
        };
        let cold = shot(true)?;
        assert!(cold[0] > cold[1]);
        let warm = shot(true)?;
        assert!(warm[1] > warm[0]);
        shot(false)?;
        assert!(cold == shot(true)?);
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    #[ignore = "requires a graphics adapter and XRACK_TEST_XRS_SHADER"]
    fn render_feature_offline_effect_ranges() -> Result<(), Box<dyn std::error::Error>> {
        use xrack_runtime::{Length, Node, Value};
        let Some(tool) = std::env::var_os("XRACK_TEST_XRS_SHADER") else {
            return Ok(());
        };
        let folder = std::env::temp_dir().join(format!("xrack-feature-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let gain = folder.join("gain.wgsl");
        let blur = folder.join("blur.wgsl");
        std::fs::write(&gain, GAIN)?;
        std::fs::write(
            &blur,
            include_str!("../../../examples/puzzle3d/effects/blur.wgsl"),
        )?;
        let mut renderer = pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let native = crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native;
        let metal = renderer.device.adapter_info().backend == wgpu::Backend::Metal;
        // A sharp edge and an odd-sized viewport exercise halo clamps and
        // partial workgroups. A solid background cannot detect a stale tap.
        let pattern = RenderFeature::new(
            "edge",
            [RenderFeaturePass::new(
                "edge",
                "fn scene_effect(uv: vec2f) -> vec4f {
                return vec4f(uv.x, step(0.35, uv.x + 0.15 * uv.y), uv.y, 1.0);
            }",
            )],
        )?;
        let _pattern = register_render_feature("test/pattern", pattern)?;
        let mut node = Node::new("SceneView3D", Some("offline-view"));
        node.properties.insert("width", Length(67.).into());
        node.properties.insert("height", Length(53.).into());
        node.properties.insert(
            "render-extensions",
            Value::StringList(vec!["test/pattern".into(), "test/ranges".into()]),
        );
        let mut root = Node::new("Window", None);
        root.children.push(node);
        let mut draw = |feature| -> Result<_, Box<dyn std::error::Error>> {
            let _handle = register_render_feature("test/ranges", feature)?;
            let (shot, report) = crate::measure_render_features(|| {
                renderer.snapshot(&root, 67, 53, 1., &Default::default())
            });
            let stats = report
                .samples
                .iter()
                .find(|s| s.name == "test/ranges")
                .ok_or("missing range report")?;
            Ok((shot?.rgba, stats.passes, stats.route))
        };
        for (name, sequence, engine, expected, route) in [
            (
                "single",
                "g".to_owned(),
                "",
                1,
                "offline sequential fallback",
            ),
            ("long", "g".repeat(11), "", 1, "aot-fused"),
            ("split", "g".repeat(33), "", 2, "aot-segmented"),
            ("horizontal", "gxg".into(), "raster", 1, "aot-fused"),
            ("vertical", "gxyg".into(), "compute", 1, "aot-compute"),
            ("dual", "gxyg".into(), "", 1, "aot-compute"),
            ("automatic", "gxyxy".into(), "", 1, "aot-compute"),
            ("windows", "x".repeat(9), "compute", 2, "aot-segmented"),
            ("mixed", "ggfgg".into(), "", 3, "aot-segmented"),
            (
                "changed",
                "gxg".into(),
                "",
                3,
                "offline sequential fallback",
            ),
        ] {
            let mut cmd = std::process::Command::new(&tool);
            cmd.args(["--kind", "effects", "--emit", "feature"]);
            if metal {
                cmd.arg("--metal");
            }
            if !engine.is_empty() {
                cmd.args(["--engine", engine]);
            }
            let mut parameters = Vec::new();
            for ch in sequence.chars() {
                let (file, offset, params) = match ch {
                    'x' => (
                        &blur,
                        "1,0",
                        [if name == "changed" { 2. } else { 1. }, 0., 0.],
                    ),
                    'y' => (&blur, "0,1", [0., 1., 0.]),
                    'f' => (&blur, "0.5,0", [0.5, 0., 0.]),
                    _ => (&gain, "0,0", [0.98, 0.995, 1.]),
                };
                cmd.arg("-i").arg(file).args(["--offset", offset]);
                parameters.push(params);
            }
            let output = cmd.output()?;
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let package = std::str::from_utf8(&output.stdout)?;
            let candidate = if name == "changed" {
                let mut initial = parameters.clone();
                initial[1][0] = 1.;
                RenderFeature::from_compiled_effects(package, &initial)?
                    .with_parameters(&parameters)?
            } else {
                RenderFeature::from_compiled_effects(package, &parameters)?
            };
            let mut raw: serde_json::Value = serde_json::from_str(package)?;
            if name == "dual" {
                assert_eq!(raw["runs"][0]["alternate"]["engine"], "compute");
                assert_eq!(raw["runs"][0]["unit_strength"], true);
                let alt = &raw["runs"][0]["alternate"];
                let small = &raw["runs"][0]["compact"];
                assert_eq!(small["engine"], "compute");
                assert!(small["shared"].as_u64().unwrap() < alt["shared"].as_u64().unwrap());
                let mut invalid_size = raw.clone();
                invalid_size["runs"][0]["compact"]["shared"] = 0.into();
                assert!(
                    RenderFeature::from_compiled_effects(&invalid_size.to_string(), &parameters)
                        .is_err()
                );
                let run = &candidate.compiled().unwrap().runs[0];
                let mut altered = candidate.image_chain().unwrap().passes().to_vec();
                altered[1].strength = 0.5;
                assert!(!run.matches(&model_passes(VecModel::from(altered), Some)));
                let mut invalid = raw.clone();
                invalid["runs"][0]["unit_strength"] = 1.into();
                assert!(
                    RenderFeature::from_compiled_effects(&invalid.to_string(), &parameters)
                        .is_err()
                );
            }
            if name == "split" {
                let mut invalid = raw.clone();
                invalid["runs"][1]["first"] = 0.into();
                assert!(
                    RenderFeature::from_compiled_effects(&invalid.to_string(), &parameters)
                        .is_err()
                );
            }
            raw["runs"] = serde_json::json!([]);
            let reference = RenderFeature::from_compiled_effects(&raw.to_string(), &parameters)?;
            let (original, before, _) = draw(reference)?;
            let (actual, after, path) = draw(candidate)?;
            assert_eq!(before, Some(sequence.len() as u64));
            assert!(original.chunks_exact(4).any(|p| p != &original[..4]));
            assert_eq!(actual.len(), original.len());
            let diff = actual
                .iter()
                .zip(&original)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            println!("{name} route={path} passes={after:?} max_channel_delta={diff}");
            if name == "dual" && !native {
                assert!(matches!(path, "aot-fused" | "aot-compute"));
                assert_eq!(after, Some(1));
                assert!(diff <= 1);
                continue;
            }
            if name == "changed"
                && crate::RenderOptimizer::live_available()
                && !native
                && std::env::var_os("XRACK_XRG_EFFECTS").is_none()
                && std::env::var_os("XRACK_XRG_COMPILE").is_none()
            {
                assert_eq!((after, path), (Some(1), "xrs-fused"));
                assert!(diff <= 1);
                continue;
            }
            assert_eq!(
                after,
                if native { before } else { Some(expected) },
                "{name}"
            );
            assert_eq!(
                path,
                if native {
                    "offline sequential fallback"
                } else {
                    route
                },
                "{name}"
            );
            assert!(
                diff <= if before == after { 0 } else { 1 },
                "{name}: {diff}"
            );
        }
        std::fs::remove_file(gain)?;
        std::fs::remove_file(blur)?;
        std::fs::remove_dir(folder)?;
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    #[ignore = "requires a graphics adapter for viewport readback"]
    fn render_feature_viewport_matches_the_authored_chain() -> Result<(), Box<dyn std::error::Error>>
    {
        use xrack_runtime::{Color, Length, Node, Value};
        let mut renderer = pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let feature = RenderFeature::new("out", [gain("out").input("first"), gain("first")])?;
        let mut view = Node::new("SceneView3D", Some("feature-view"));
        view.properties.insert("width", Length(64.).into());
        view.properties.insert("height", Length(64.).into());
        view.properties
            .insert("scene-background", Value::Color(Color(0xe08040ff)));
        view.properties.insert("cache-rendering", Value::Bool(true));
        let mut root = Node::new("Window", None);
        root.children.push(view);
        let draw = |renderer: &mut crate::Renderer, root: &Node| {
            renderer
                .snapshot(root, 64, 64, 1., &Default::default())
                .map(|image| image.rgba)
        };
        let plain = draw(&mut renderer, &root)?;
        // The compiler's command-line smoke test supplies a gain, curve and
        // tint package. Ordinary renderer tests do not link the compiler.
        if let Some(path) = std::env::var_os("XRACK_TEST_EFFECT_PACKAGE") {
            let package = std::fs::read_to_string(path)?;
            let mut raw: serde_json::Value = serde_json::from_str(&package)?;
            let backend_metal = renderer.device.adapter_info().backend == wgpu::Backend::Metal;
            for gain in [0.5, 1.25] {
                let params = [[gain, 0., 0.], [0.; 3], [1., 0.25, 0.5]];
                let baked = RenderFeature::from_compiled_effects(&package, &params)?;
                assert!(!can_join(&baked));
                if gain == 0.5 {
                    assert!(renderer.prewarm_render_feature(&baked)? > 0);
                    let start = std::time::Instant::now();
                    while renderer.poll_render_features() != 0 {
                        assert!(start.elapsed().as_secs() < 30);
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    assert_eq!(renderer.prewarm_render_feature(&baked)?, 0);
                    assert_eq!(
                        RenderFeature::compose(&[baked.clone(), baked.clone()])?.pass_count(),
                        6
                    );
                }
                let mut reference = root.clone();
                reference.children[0].set_property(
                    "scene-effects",
                    Value::SceneEffects(baked.image_chain().unwrap().clone()),
                );
                let expected = draw(&mut renderer, &reference)?;
                assert_ne!(plain, expected);
                let mut selected = root.clone();
                selected.children[0].set_property(
                    "render-extensions",
                    Value::StringList(vec!["test/offline".into()]),
                );
                let handle = register_render_feature("test/offline", baked)?;
                let (shot, report) =
                    crate::measure_render_features(|| draw(&mut renderer, &selected));
                let actual = shot?;
                let sample = report
                    .samples
                    .iter()
                    .find(|s| s.name == "test/offline")
                    .ok_or("no offline effect")?;
                let fused = backend_metal == raw["metal"].as_bool().unwrap()
                    && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
                assert_eq!(sample.passes, Some(if fused { 1 } else { 3 }));
                let delta = actual
                    .iter()
                    .zip(&expected)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                println!(
                    "offline route={} passes={:?} maximum_channel_difference={delta}",
                    sample.route, sample.passes
                );
                assert!(delta <= 1);
                drop(handle);
            }
            assert!(RenderFeature::from_compiled_effects(&package, &[[0.; 3]; 2]).is_err());
            assert_eq!(raw["format"], "xrack.effects.v2");
            raw["runs"][0]["wgsl"] = "invalid".into();
            assert!(RenderFeature::from_compiled_effects(&raw.to_string(), &[[0.; 3]; 3]).is_err());
        }
        let mut authored = root.clone();
        authored.children[0].properties.insert(
            "scene-effects",
            Value::SceneEffects(feature.image_chain().unwrap().clone()),
        );
        let expected = draw(&mut renderer, &authored)?;
        assert_ne!(plain, expected);
        let name = "test/feature/grade";
        root.children[0].properties.insert(
            "render-extensions",
            Value::StringList(vec![name.into(), name.into()]),
        );
        let handle = register_render_feature(name, feature)?;
        let before = renderer.scene_draw_stats().custom_effect_passes;
        let actual = draw(&mut renderer, &root)?;
        assert_eq!(actual, expected);
        let passes = renderer.scene_draw_stats().custom_effect_passes - before;
        println!(
            "render feature backend={:?}, passes={passes}",
            renderer.device.adapter_info().backend
        );
        #[cfg(all(xrg_experiment, xrg_live))]
        match crate::optimization::setting("XRACK_XRG_EFFECTS").as_deref() {
            Ok("off" | "rust" | "mlir") => assert_eq!(passes, 2),
            Err(_) if std::env::var_os("XRACK_XRG_COMPILE").is_none() => {
                assert_eq!(passes, 1, "the two same-pixel passes should fuse");
            }
            _ => {}
        }
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        assert_eq!(passes, 2);
        assert_eq!(draw(&mut renderer, &root)?, expected);
        drop(handle);
        assert_eq!(draw(&mut renderer, &root)?, plain);

        // The second feature swaps red and green. It must run after both
        // named producers and before the authored red gain.
        let swap = "fn scene_effect(uv: vec2f) -> vec4f { return scene_color(uv).grba; }";
        let joined = RenderFeature::new(
            "out",
            [
                gain("a"),
                gain("b"),
                RenderFeaturePass::new("out", JOIN).input("a").buffer("b"),
            ],
        )?;
        let _grade = register_render_feature(name, joined)?;
        let _swap = register_render_feature(
            "test/swap",
            RenderFeature::new("out", [RenderFeaturePass::new("out", swap)])?,
        )?;
        root.children[0].properties.insert(
            "render-extensions",
            Value::StringList(vec![name.into(), "test/swap".into()]),
        );
        root.children[0].properties.insert(
            "scene-effects",
            Value::SceneEffects(
                RenderFeature::new("out", [gain("out")])?
                    .image_chain()
                    .unwrap()
                    .clone(),
            ),
        );
        let reference = RenderFeature::new(
            "last",
            [
                gain("first"),
                RenderFeaturePass::new("middle", swap).input("first"),
                gain("last").input("middle"),
            ],
        )?;
        authored.children[0].properties.insert(
            "scene-effects",
            Value::SceneEffects(reference.image_chain().unwrap().clone()),
        );
        let expected = draw(&mut renderer, &authored)?;
        let before = renderer.scene_draw_stats().custom_effect_passes;
        // The local Rust scheduler also shares equivalent branch outputs.
        // Capture the actual producer edge so a missing stage cannot satisfy
        // the physical pass count without feeding the join.
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        let (pixels, graph) = crate::rdg::capture(|| draw(&mut renderer, &root));
        #[cfg(all(xrg_experiment, xrg_live))]
        let pixels = draw(&mut renderer, &root);
        assert_eq!(pixels?, expected);
        let passes = renderer.scene_draw_stats().custom_effect_passes - before;
        println!("render feature joined graph plus swap and authored gain, passes={passes}");
        #[cfg(all(xrg_experiment, xrg_live))]
        if crate::optimization::setting("XRACK_XRG_EFFECTS").is_err()
            && std::env::var_os("XRACK_XRG_COMPILE").is_none()
        {
            assert_eq!(
                passes, 4,
                "identical branch outputs should share a producer"
            );
        }
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        {
            assert!(graph.issues.is_empty(), "{:?}", graph.issues);
            let local = graph
                .graphs
                .iter()
                .find(|(name, _)| name == "local scene effects");
            if crate::rdg::adaptive() {
                assert_eq!(passes, 4, "identical inputs must share one gain");
                let (_, plan) = local.ok_or("missing local branch schedule")?;
                let producers: Vec<_> = plan
                    .passes
                    .iter()
                    .filter(|p| matches!(p.name.as_str(), "effect 0" | "effect 1"))
                    .collect();
                assert_eq!(producers.len(), 1);
                let join = plan
                    .passes
                    .iter()
                    .find(|p| p.name == "effect 2")
                    .ok_or("missing branch join")?;
                assert_eq!(join.dependencies, [producers[0].index]);
            } else {
                assert_eq!(passes, 5, "sequential path must run both gains");
                assert!(local.is_none());
            }
        }

        // Two independent registrations with identical local output names.
        let _a = register_render_feature("grade/a", RenderFeature::new("out", [gain("out")])?)?;
        let _b = register_render_feature("grade/b", RenderFeature::new("out", [gain("out")])?)?;
        root.children[0].remove_property("scene-effects");
        root.children[0].set_property(
            "render-extensions",
            Value::StringList(vec!["grade/a".into(), "grade/b".into()]),
        );
        let (shot, mut report) = crate::measure_render_features(|| draw(&mut renderer, &root));
        let actual = shot?;
        renderer.poll_viewport_gpu_timing();
        report.poll();
        let sample = report
            .samples
            .iter()
            .find(|s| s.name == "grade/a + grade/b")
            .ok_or("missing combined image graph")?;
        let mut reference = root.clone();
        reference.children[0].remove_property("render-extensions");
        reference.children[0].set_property(
            "scene-effects",
            Value::SceneEffects(
                RenderFeature::new("b", [gain("a"), gain("b").input("a")])?
                    .image_chain()
                    .unwrap()
                    .clone(),
            ),
        );
        assert!(actual == draw(&mut renderer, &reference)?);
        println!(
            "joint feature graph route={} passes={:?} gpu={:?}",
            sample.route, sample.passes, sample.gpu_nanos
        );
        if crate::RenderOptimizer::live_available()
            && crate::optimization::setting("XRACK_XRG_EFFECTS").is_err()
            && std::env::var_os("XRACK_XRG_COMPILE").is_none()
        {
            assert_eq!((sample.route, sample.passes), ("xrs-fused", Some(1)));
        }
        renderer.set_frame_cache_budget(Some(0));
        assert_eq!(renderer.scene3d.feature_scratch_bytes(), 0);
        assert!(actual == draw(&mut renderer, &root)?);
        Ok(())
    }
}
