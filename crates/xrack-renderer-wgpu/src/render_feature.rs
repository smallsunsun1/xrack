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
        if self.buffers.len() > MAX_BUFFERS {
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
        let buffers = self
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
        // The runtime resolves a nonempty, unbound primary input to the
        // original image. The empty string has different semantics (previous).
        Ok(pass.with_buffers(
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
            Kind::Images(_) => {}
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
            Kind::Images(chain) => Some(chain),
            _ => None,
        }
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

    /// Live image passes before optimization. Native groups return zero
    /// because their work depends on the camera, visible objects and caches.
    pub fn pass_count(&self) -> usize {
        self.image_chain().map_or(0, |chain| chain.passes().len())
    }
}

#[derive(Clone)]
pub(crate) struct ImageBatch {
    pub names: Arc<str>,
    pub feature: RenderFeature,
}

// A chain-local original is observable independently of the primary input.
// Preserve this boundary, depth and vertex contracts, and differing grids.
fn can_join(feature: &RenderFeature) -> bool {
    feature.image_chain().is_some_and(|chain| {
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
            let route = chain.route(i)?;
            let input = match route.input {
                Input::Previous => (base + i).checked_sub(1),
                Input::Original => base.checked_sub(1),
                Input::Named(j) => Some(base + j),
            }
            .map_or_else(|| "original".to_owned(), |j| j.to_string());
            let mut buffers = Vec::with_capacity(route.buffers.len());
            for binding in &route.buffers {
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
                    names: names.into(),
                    feature,
                });
                rest = &rest[count..];
            } else {
                result.push(ImageBatch {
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
        assert_eq!(draw(&mut renderer, &root)?, expected);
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
        assert_eq!(passes, 5);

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
