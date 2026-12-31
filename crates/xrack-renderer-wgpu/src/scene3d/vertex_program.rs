use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::Arc,
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::material_shader::{
    INTERFACE, MaterialHooks, VALIDATION_TEXTURES, VERTEX_APPLICATION, shader_overrides,
};
use xrack_runtime::scene_effect::{CAPTURE_POSITION, CaptureShaderConstants};

use super::deform::shader_source;

struct Program<K> {
    source: Arc<str>,
    constants: ShaderValues,
    module: Option<wgpu::ShaderModule>,
    variants: HashMap<K, wgpu::RenderPipeline>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct ShaderValues(Vec<(Arc<str>, u64)>);

impl ShaderValues {
    pub fn resolve(source: Option<&str>, constants: &CaptureShaderConstants) -> Self {
        if constants.is_empty() {
            return Self::default();
        }
        Self(
            source
                .into_iter()
                .flat_map(shader_overrides)
                .filter_map(|definition| {
                    let value = definition.convert(constants.get(definition.name)?)?;
                    Some((Arc::from(definition.key), value.to_bits()))
                })
                .collect(),
        )
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, f64)> {
        self.0
            .iter()
            .map(|(key, value)| (key.as_ref(), f64::from_bits(*value)))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(super) struct VertexPipelines<K> {
    source: Cow<'static, str>,
    module: wgpu::ShaderModule,
    variants: HashMap<K, wgpu::RenderPipeline>,
    programs: VecDeque<Program<K>>,
}

impl<K: Eq + Hash> VertexPipelines<K> {
    pub fn new(device: &wgpu::Device, source: impl Into<Cow<'static, str>>) -> Self {
        let source = source.into();
        Self {
            module: module(device, &MaterialHooks::default().prepare(""), &source),
            source,
            variants: HashMap::new(),
            programs: VecDeque::new(),
        }
    }

    pub fn get(
        &mut self,
        device: &wgpu::Device,
        source: Option<&Arc<str>>,
        key: K,
        create: impl Fn(&wgpu::ShaderModule) -> wgpu::RenderPipeline,
    ) -> &wgpu::RenderPipeline {
        self.get_with_constants(
            device,
            source,
            &CaptureShaderConstants::default(),
            key,
            |module, _| create(module),
        )
    }

    pub fn get_with_constants(
        &mut self,
        device: &wgpu::Device,
        source: Option<&Arc<str>>,
        constants: &CaptureShaderConstants,
        key: K,
        create: impl Fn(&wgpu::ShaderModule, &ShaderValues) -> wgpu::RenderPipeline,
    ) -> &wgpu::RenderPipeline {
        if let Some(source) = source {
            let constants = ShaderValues::resolve(Some(source), constants);
            let index = self
                .programs
                .iter()
                .position(|program| program.source == *source && program.constants == constants);
            if index != Some(0) {
                let program = index.and_then(|index| self.programs.remove(index)).unwrap_or_else(|| {
                    let module = self.programs.iter().find(|program| program.source == *source)
                        .map(|program| program.module.clone()).unwrap_or_else(|| {
                            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                            let module = module(device, source, &self.source);
                            match pollster::block_on(scope.pop()) {
                                Some(error) => {
                                    tracing::warn!(%error, "XRack disabled an invalid vertex program in an auxiliary pass");
                                    None
                                }
                                None => Some(module),
                            }
                        });
                    Program { source: source.clone(), constants, module, variants: HashMap::new() }
                });
                self.programs.truncate(15);
                self.programs.push_front(program);
            }
            if let Some(program) = self.programs.front_mut() {
                return program.variants.entry(key).or_insert_with(|| {
                    let Some(module) = &program.module else {
                        return create(&self.module, &ShaderValues::default());
                    };
                    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                    let pipeline = create(module, &program.constants);
                    if let Some(error) = pollster::block_on(scope.pop()) {
                        tracing::warn!(%error, "XRack fell back to undeformed geometry in an auxiliary pass");
                        create(&self.module, &ShaderValues::default())
                    } else {
                        pipeline
                    }
                });
            }
        }
        self.variants
            .entry(key)
            .or_insert_with(|| create(&self.module, &ShaderValues::default()))
    }
}

fn module(device: &wgpu::Device, program: &str, pass: &str) -> wgpu::ShaderModule {
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack 3D vertex program"),
        source: crate::rdg::shader_values::source(device,shader_source(&format!(
            "{program}\n{INTERFACE}\n{CAPTURE_POSITION}\n{VALIDATION_TEXTURES}\n{VERTEX_APPLICATION}\n{pass}"
        ))),
    })
}
