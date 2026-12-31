//! The public wgpu SPIR-V entry point takes a finished shader and an
//! explicit layout. Use wgpu-core's own validator and layout derivation
//! before emitting any native words. Only built-in compute modules enter.
use std::{borrow::Cow, sync::OnceLock};
use wgpu::{naga as n, wgc::validation as v};
use xrack_painter::renderer::programs::{DevicePrograms, ProgramCache};

pub(super) fn supported(adapter: &wgpu::Adapter) -> bool {
    if !adapter
        .features()
        .contains(wgpu::Features::PASSTHROUGH_SHADERS)
        || !adapter.get_downlevel_capabilities().is_webgpu_compliant()
    {
        return false;
    }
    // SAFETY: query immutable adapter properties while the HAL guard is live.
    let Some(hal) = (unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }) else {
        return false;
    };
    hal.physical_device_capabilities().properties().api_version >= ash::vk::API_VERSION_1_2
        && hal.shared_instance().instance_api_version() >= ash::vk::API_VERSION_1_2
}

pub(super) struct Kernel {
    module: n::Module,
    info: n::valid::ModuleInfo,
    portable: OnceLock<wgpu::ShaderModule>,
    graphics: OnceLock<wgpu::ShaderModule>,
}

impl Kernel {
    pub(super) fn new(device: &wgpu::Device, source: &wgpu::ShaderSource<'_>) -> Option<Self> {
        if !device
            .features()
            .contains(wgpu::Features::PASSTHROUGH_SHADERS)
            || device.adapter_info().backend != wgpu::Backend::Vulkan
        {
            return None;
        }
        let module = match source {
            wgpu::ShaderSource::Wgsl(text) => n::front::wgsl::parse_str(text).ok()?,
            wgpu::ShaderSource::Naga(module) => module.as_ref().clone(),
            _ => return None,
        };
        if !module
            .entry_points
            .iter()
            .any(|ep| ep.stage == n::ShaderStage::Compute)
            || module
                .global_variables
                .iter()
                .any(|(_, var)| var.space == n::AddressSpace::Immediate)
            || module
                .types
                .iter()
                .any(|(_, ty)| matches!(ty.inner, n::TypeInner::BindingArray { .. }))
        {
            return None;
        }
        let info = validator(device)
            .validate(&module)
            .inspect_err(|error| {
                tracing::warn!(%error, "Cannot specialize the built-in Vulkan compute module");
                #[cfg(test)]
                eprintln!("XRack compute module validation: {error:?}");
            })
            .ok()?;
        Some(Self {
            module,
            info,
            portable: OnceLock::new(),
            graphics: OnceLock::new(),
        })
    }

    pub(super) fn graphics(&self, d: &wgpu::Device) -> &wgpu::ShaderModule {
        self.graphics.get_or_init(|| {
            // Mixed libraries also contain vertex and fragment entries.
            // Do not compile unrelated compute workgroup variables for them.
            let mut module = self.module.clone();
            module
                .entry_points
                .retain(|ep| ep.stage != n::ShaderStage::Compute);
            n::compact::compact(&mut module, n::compact::KeepUnused::No);
            d.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack world graphics"),
                source: crate::rdg::shader_values::source(
                    d,
                    wgpu::ShaderSource::Naga(Cow::Owned(module)),
                ),
            })
        })
    }

    pub(super) fn portable(&self, d: &wgpu::Device) -> &wgpu::ShaderModule {
        self.portable.get_or_init(|| {
            d.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack compute"),
                source: wgpu::ShaderSource::Naga(Cow::Owned(self.module.clone())),
            })
        })
    }

    pub(super) fn pipeline(
        &self,
        d: &wgpu::Device,
        entry: &str,
        options: &wgpu::PipelineCompilationOptions<'_>,
    ) -> Result<wgpu::ComputePipeline, String> {
        let constants = options
            .constants
            .iter()
            .map(|&(name, value)| (name.to_owned(), value))
            .collect();
        let stage = n::ShaderStage::Compute;
        let (module, _) = n::back::pipeline_constants::process_overrides(
            &self.module,
            &self.info,
            Some((stage, entry)),
            &constants,
        )
        .map_err(|e| e.to_string())?;
        let info = validator(d).validate(&module).map_err(|e| e.to_string())?;
        let limits = d.limits();
        let mut groups = v::BindingLayoutSource::new_derived(&limits);
        let interface = v::Interface::new(&module, &info, limits);
        interface
            .check_stage(
                &mut groups,
                &mut Default::default(),
                entry,
                v::ShaderStageForValidation::Compute,
                v::StageIo::default(),
                None,
            )
            .map_err(|e| e.to_string())?;
        let v::BindingLayoutSource::Derived(groups) = groups else {
            return Err("missing compute binding layout".into());
        };
        let count = groups
            .iter()
            .rposition(|g| !g.is_empty())
            .map_or(0, |i| i + 1);
        let mut binding_map = n::back::spv::BindingMap::default();
        let layouts = groups[..count]
            .iter()
            .enumerate()
            .map(|(group, g)| {
                (!g.is_empty()).then(|| {
                    let mut entries = g.values().copied().collect::<Vec<_>>();
                    dense_bindings(group as u32, &mut entries, &mut binding_map);
                    d.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some(entry),
                        entries: &entries,
                    })
                })
            })
            .collect::<Vec<_>>();
        let layout = d.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(entry),
            bind_group_layouts: &layouts.iter().map(Option::as_ref).collect::<Vec<_>>(),
            immediate_size: 0,
        });
        let [x, y, z] = module
            .entry_points
            .iter()
            .find(|ep| ep.name == entry && ep.stage == stage)
            .ok_or("missing compute entry")?
            .workgroup_size;
        let words = encode(
            &module,
            &info,
            entry,
            options.zero_initialize_workgroup_memory,
            binding_map,
        )?;
        let key = crate::scene3d::xrs_profile::hash(&words);
        let shader = ProgramCache::builtin_shader(d, "Vulkan compute", key, || {
            let point = wgpu::PassthroughShaderEntryPoint {
                name: Cow::Borrowed(entry),
                workgroup_size: (x, y, z),
            };
            // SAFETY: XRack owns the source. The selected entry, overrides,
            // binding sizes and workgroup limits were checked above. The
            // writer retains bounds checks and initialization, and the layout
            // pass changes no instruction or externally visible type.
            unsafe {
                d.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                    label: Some(entry),
                    entry_points: Cow::Borrowed(std::slice::from_ref(&point)),
                    spirv: Some(Cow::Borrowed(&words)),
                    ..Default::default()
                })
            }
        });
        Ok(d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        }))
    }
}

// The public bind group uses the original binding numbers. The Vulkan
// backend packs each sorted layout into consecutive descriptor indices.
fn dense_bindings(
    group: u32,
    entries: &mut [wgpu::BindGroupLayoutEntry],
    map: &mut n::back::spv::BindingMap,
) {
    entries.sort_unstable_by_key(|e| e.binding);
    for (i, e) in entries.iter().enumerate() {
        map.insert(
            n::ResourceBinding {
                group,
                binding: e.binding,
            },
            n::back::spv::BindingInfo {
                descriptor_set: group,
                binding: i as u32,
                binding_array_size: e.count.map(|n| n.get()),
            },
        );
    }
}

fn validator(device: &wgpu::Device) -> n::valid::Validator {
    wgpu::wgc::device::create_validator(
        device.features(),
        wgpu::DownlevelFlags::compliant(),
        n::valid::ValidationFlags::all(),
    )
}

#[test]
fn rdg_spirv_compacts_sparse_descriptors_per_group_in_binding_order() {
    let entry = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let mut map = n::back::spv::BindingMap::default();
    let mut first = [entry(9), entry(0), entry(4)];
    dense_bindings(0, &mut first, &mut map);
    dense_bindings(2, &mut [entry(9)], &mut map);
    assert_eq!(first.map(|e| e.binding), [0, 4, 9]);
    for (group, binding, dense) in [(0, 0, 0), (0, 4, 1), (0, 9, 2), (2, 9, 0)] {
        let mapped = &map[&n::ResourceBinding { group, binding }];
        assert_eq!((mapped.descriptor_set, mapped.binding), (group, dense));
    }
}

fn encode(
    module: &n::Module,
    info: &n::valid::ModuleInfo,
    entry: &str,
    initialize: bool,
    binding_map: n::back::spv::BindingMap,
) -> Result<Vec<u32>, String> {
    use n::back::spv;
    use n::proc::BoundsCheckPolicy::{ReadZeroSkipWrite, Restrict};
    let mut options = spv::Options {
        // The 1.4 profile permits copies of the same structured record
        // between private ray state and a storage-buffer work list.
        lang_version: (1, 4),
        binding_map,
        fake_missing_bindings: false,
        zero_initialize_workgroup_memory: if initialize {
            spv::ZeroInitializeWorkgroupMemoryMode::Polyfill
        } else {
            spv::ZeroInitializeWorkgroupMemoryMode::None
        },
        ..Default::default()
    };
    // Atomic pointers need a valid address at every invocation. Use the
    // bounded index policy supported by Naga for both loads and atomics.
    options.bounds_check_policies.index = Restrict;
    options.bounds_check_policies.buffer = Restrict;
    options.bounds_check_policies.image_load = ReadZeroSkipWrite;
    let pipeline = spv::PipelineOptions {
        shader_stage: n::ShaderStage::Compute,
        entry_point: entry.into(),
    };
    let words =
        spv::write_vec(module, info, &options, Some(&pipeline)).map_err(|e| e.to_string())?;
    super::legalize(words)
}
