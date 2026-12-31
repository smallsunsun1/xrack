//! Shared adapter policy for normal renderers and headless validation.
//! Adapter features describe availability. Only a verified device can pass
//! the native-query requirement.
use crate::scene3d::ray::native;
use serde_json::{Value, json};
use wgpu as w;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum GpuRequirement {
    #[default]
    Any,
    Hardware,
    Query,
    Dedicated,
}

/// Allocation policy for a whole graphics device. Compact favors smaller
/// suballocation blocks in document and dashboard applications. It does
/// not lower rendering quality or impose a hard memory limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuMemoryHint {
    #[default]
    Performance,
    Compact,
}

impl GpuMemoryHint {
    pub(super) fn backend(self) -> w::MemoryHints {
        match self {
            Self::Performance => w::MemoryHints::Performance,
            Self::Compact => w::MemoryHints::MemoryUsage,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GpuSelection {
    pub backend: Option<w::Backend>,
    /// A nonnegative enumeration index or a unique case-insensitive name fragment.
    pub adapter: Option<String>,
    pub power: w::PowerPreference,
    pub require: GpuRequirement,
    pub memory_hint: GpuMemoryHint,
}
impl Default for GpuSelection {
    fn default() -> Self {
        Self {
            backend: None,
            adapter: None,
            power: w::PowerPreference::LowPower,
            require: GpuRequirement::Any,
            memory_hint: GpuMemoryHint::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GpuCapabilities {
    pub info: w::AdapterInfo,
    pub available: w::Features,
    pub limits: w::Limits,
    pub query_blocker: Option<&'static str>,
    pub enabled: Option<w::Features>,
    pub device_limits: Option<w::Limits>,
}

// Cold software pipelines can take longer than the normal screenshot
// budget. Caller-supplied deadlines are independent of this policy.
pub(crate) fn extended_readback(backend: w::Backend, ty: w::DeviceType) -> bool {
    ty == w::DeviceType::Cpu && matches!(backend, w::Backend::Vulkan | w::Backend::Dx12)
}

fn physical(ty: w::DeviceType) -> bool {
    matches!(
        ty,
        w::DeviceType::IntegratedGpu | w::DeviceType::DiscreteGpu
    )
}

// wgpu exposes inline-query support, not the presence of dedicated units.
// This conservative model classification is only used for lab admission.
fn dedicated(backend: w::Backend, vendor: u32, name: &str) -> Option<bool> {
    if backend == w::Backend::Metal
        && let Some(chip) = name
            .strip_prefix("Apple M")
            .and_then(|s| s.split_whitespace().next())
    {
        return match chip {
            "1" | "2" => Some(false),
            "3" | "4" | "5" => Some(true),
            _ => None,
        };
    }
    if vendor == 0x10de
        && let Some(model) = name
            .strip_prefix("NVIDIA GeForce RTX ")
            .and_then(|s| s.split_whitespace().next())
        && model.len() == 4
        && model.bytes().all(|b| b.is_ascii_digit())
        && matches!(&model[..2], "20" | "30" | "40" | "50")
    {
        return Some(true);
    }
    None
}

impl GpuCapabilities {
    pub fn read(adapter: &w::Adapter, device: Option<&w::Device>) -> Self {
        Self {
            info: adapter.get_info(),
            available: adapter.features(),
            limits: adapter.limits(),
            query_blocker: native::query_blocker(adapter),
            enabled: device.map(w::Device::features),
            device_limits: device.map(w::Device::limits),
        }
    }
    pub fn physical(&self) -> bool {
        physical(self.info.device_type)
    }
    /// Known GPU family, never inferred from successful query execution alone.
    pub fn dedicated_by_model(&self) -> Option<bool> {
        dedicated(self.info.backend, self.info.vendor, &self.info.name)
    }
    pub fn json(&self) -> Value {
        let info = &self.info;
        let limits = |l: &w::Limits| {
            json!({
                "max_texture_dimension_2d":l.max_texture_dimension_2d,
                "max_buffer_size":l.max_buffer_size,
                "storage_buffers_per_stage":l.max_storage_buffers_per_shader_stage,
                "storage_textures_per_stage":l.max_storage_textures_per_shader_stage,
                "max_storage_binding_bytes":l.max_storage_buffer_binding_size,
                "blas_primitives":l.max_blas_primitive_count,"blas_geometries":l.max_blas_geometry_count,
                "tlas_instances":l.max_tlas_instance_count,"acceleration_structures_per_stage":l.max_acceleration_structures_per_shader_stage
            })
        };
        let features = |f: w::Features| {
            json!({
                "ray_query":f.contains(w::Features::EXPERIMENTAL_RAY_QUERY),
                "timestamp_query":f.contains(w::Features::TIMESTAMP_QUERY),
                "pipeline_cache":f.contains(w::Features::PIPELINE_CACHE),
                "indirect_first_instance":f.contains(w::Features::INDIRECT_FIRST_INSTANCE)
            })
        };
        json!({"name":info.name,"backend":info.backend.to_str(),"type":format!("{:?}",info.device_type),
            "physical":self.physical(),"dedicated_by_model":self.dedicated_by_model(),
            "vendor":info.vendor,"device":info.device,"pci_bus":info.device_pci_bus_id,
            "driver":info.driver,"driver_info":info.driver_info,"query_blocker":self.query_blocker,
            "available":features(self.available),"enabled":self.enabled.map(features),
            "adapter_limits":limits(&self.limits),"device_limits":self.device_limits.as_ref().map(limits)})
    }

    fn admissible(&self, require: GpuRequirement) -> Result<(), String> {
        if require == GpuRequirement::Any {
            return Ok(());
        }
        if !self.physical() {
            return Err(format!(
                "{} is not a physical GPU ({:?})",
                self.info.name, self.info.device_type
            ));
        }
        if require == GpuRequirement::Hardware {
            return Ok(());
        }
        if let Some(reason) = self.query_blocker {
            return Err(format!("{} cannot run Ray Query: {reason}", self.info.name));
        }
        if require == GpuRequirement::Dedicated && self.dedicated_by_model() != Some(true) {
            return Err(format!(
                "{} has no confirmed dedicated RT units in the GPU model table",
                self.info.name
            ));
        }
        Ok(())
    }
}

fn select_named(names: &[&str], selector: &str) -> Result<usize, String> {
    let name = selector.trim().to_lowercase();
    if name.is_empty() {
        return Err("GPU selector must not be empty".into());
    }
    if let Ok(index) = name.parse::<usize>() {
        return if index < names.len() {
            Ok(index)
        } else {
            Err(format!("No GPU at index {index}"))
        };
    }
    let matches: Vec<_> = names
        .iter()
        .enumerate()
        .filter(|(_, s)| s.to_lowercase().contains(&name))
        .map(|(i, _)| i)
        .collect();
    match matches.as_slice() {
        [id] => Ok(*id),
        [] => Err(format!("No GPU matches '{selector}'")),
        _ => Err(format!(
            "Multiple GPUs match '{selector}'. Select a backend and adapter index."
        )),
    }
}

impl GpuSelection {
    pub fn from_env() -> Result<Self, String> {
        let get = |key| {
            std::env::var(key)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        };
        let backend = match get("XRACK_GPU_BACKEND").as_str() {
            "" | "auto" => None,
            "metal" => Some(w::Backend::Metal),
            "vulkan" => Some(w::Backend::Vulkan),
            "dx12" => Some(w::Backend::Dx12),
            _ => return Err("XRACK_GPU_BACKEND expects auto, metal, vulkan or dx12".into()),
        };
        let power = match get("XRACK_GPU_POWER").as_str() {
            "" | "low" => w::PowerPreference::LowPower,
            "high" => w::PowerPreference::HighPerformance,
            "none" => w::PowerPreference::None,
            _ => return Err("XRACK_GPU_POWER expects low, high or none".into()),
        };
        let require = match get("XRACK_GPU_REQUIRE").as_str() {
            "" | "any" => GpuRequirement::Any,
            "hardware" => GpuRequirement::Hardware,
            "query" => GpuRequirement::Query,
            "dedicated" => GpuRequirement::Dedicated,
            _ => return Err("XRACK_GPU_REQUIRE expects any, hardware, query or dedicated".into()),
        };
        Ok(Self {
            adapter: std::env::var("XRACK_GPU_ADAPTER").ok(),
            backend,
            power,
            require,
            memory_hint: GpuMemoryHint::default(),
        })
    }

    async fn candidates(
        &self,
        instance: &w::Instance,
        surface: Option<&w::Surface<'_>>,
    ) -> Vec<w::Adapter> {
        let mut adapters = instance.enumerate_adapters(w::Backends::all()).await;
        adapters.retain(|a| {
            self.backend.is_none_or(|v| v == a.get_info().backend)
                && surface.is_none_or(|s| a.is_surface_supported(s))
        });
        adapters.sort_by_cached_key(|a| {
            let i = a.get_info();
            (
                i.backend.to_str(),
                i.vendor,
                i.device,
                i.device_pci_bus_id,
                i.name,
            )
        });
        adapters
    }
    pub async fn enumerate(&self, instance: &w::Instance) -> Vec<GpuCapabilities> {
        self.candidates(instance, None)
            .await
            .iter()
            .map(|a| GpuCapabilities::read(a, None))
            .collect()
    }
    pub async fn select(
        &self,
        instance: &w::Instance,
        surface: Option<&w::Surface<'_>>,
    ) -> Result<w::Adapter, String> {
        if self.backend.is_none() && self.adapter.is_none() && self.require == GpuRequirement::Any {
            // Retain the platform's previous device choice by default.
            return instance
                .request_adapter(&w::RequestAdapterOptions {
                    power_preference: self.power,
                    compatible_surface: surface,
                    force_fallback_adapter: false,
                    ..Default::default()
                })
                .await
                .map_err(|e| format!("no compatible GPU adapter: {e}"));
        }
        let mut list = self.candidates(instance, surface).await;
        if list.is_empty() {
            return Err(format!("No compatible GPU for backend {:?}", self.backend));
        }
        if let Some(id) = self.adapter.as_deref() {
            let names: Vec<_> = list.iter().map(|a| a.get_info().name).collect();
            let index = select_named(&names.iter().map(String::as_str).collect::<Vec<_>>(), id)?;
            let a = list.remove(index);
            GpuCapabilities::read(&a, None).admissible(self.require)?;
            return Ok(a);
        }
        let mut rejected = Vec::new();
        list.retain(
            |a| match GpuCapabilities::read(a, None).admissible(self.require) {
                Ok(()) => true,
                Err(reason) => {
                    rejected.push(reason);
                    false
                }
            },
        );
        list.into_iter()
            .min_by_key(|a| match (self.power, a.get_info().device_type) {
                (w::PowerPreference::HighPerformance, w::DeviceType::DiscreteGpu)
                | (w::PowerPreference::LowPower, w::DeviceType::IntegratedGpu) => 0,
                (_, w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu) => 1,
                (_, w::DeviceType::VirtualGpu) => 2,
                _ => 3,
            })
            .ok_or_else(|| rejected.join(", "))
    }
    pub fn validate_device(&self, device: &w::Device, queue: &w::Queue) -> Result<(), String> {
        #[cfg(target_family = "wasm")]
        let _ = queue;
        if matches!(
            self.require,
            GpuRequirement::Query | GpuRequirement::Dedicated
        ) {
            if !device
                .features()
                .contains(w::Features::EXPERIMENTAL_RAY_QUERY)
            {
                return Err("Strict GPU verification requires XRACK_RAY_TRACING=query and an enabled Ray Query device".into());
            }
            #[cfg(not(target_family = "wasm"))]
            native::verify(device, queue).map_err(|e| e.to_string())?;
            #[cfg(target_family = "wasm")]
            return Err("Native query validation needs a native host".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_allocation_is_an_explicit_per_device_choice() {
        let normal = GpuSelection::default();
        let compact = GpuSelection {
            memory_hint: GpuMemoryHint::Compact,
            ..normal.clone()
        };
        assert!(matches!(
            normal.memory_hint.backend(),
            w::MemoryHints::Performance
        ));
        assert!(matches!(
            compact.memory_hint.backend(),
            w::MemoryHints::MemoryUsage
        ));
        assert_eq!(normal.require, compact.require);
        assert_eq!(normal.power, compact.power);
    }

    #[test]
    fn software_readback_allows_warp_and_vulkan_only() {
        for backend in [w::Backend::Dx12, w::Backend::Vulkan] {
            assert!(extended_readback(backend, w::DeviceType::Cpu));
            for ty in [
                w::DeviceType::DiscreteGpu,
                w::DeviceType::IntegratedGpu,
                w::DeviceType::VirtualGpu,
                w::DeviceType::Other,
            ] {
                assert!(!extended_readback(backend, ty));
            }
        }
        assert!(!extended_readback(w::Backend::Metal, w::DeviceType::Cpu));
    }

    #[test]
    fn selectors_are_unambiguous() {
        let names = [
            "Intel GPU",
            "NVIDIA GeForce RTX 4080",
            "NVIDIA GeForce RTX 4090",
        ];
        assert_eq!(select_named(&names, "rTx 4090").unwrap(), 2);
        assert_eq!(select_named(&names, "0").unwrap(), 0);
        for bad in ["", "4", "RTX", "Apple"] {
            assert!(select_named(&names, bad).is_err())
        }
    }
    #[test]
    fn physical_query_and_dedicated_units_are_distinct() {
        assert!(!physical(w::DeviceType::Cpu));
        assert!(!physical(w::DeviceType::VirtualGpu));
        assert!(physical(w::DeviceType::IntegratedGpu));
        assert_eq!(dedicated(w::Backend::Metal, 0, "Apple M1 Max"), Some(false));
        assert_eq!(dedicated(w::Backend::Metal, 0, "Apple M3 Pro"), Some(true));
        assert_eq!(
            dedicated(w::Backend::Vulkan, 0x10de, "NVIDIA GeForce RTX 4080"),
            Some(true)
        );
        assert_eq!(dedicated(w::Backend::Vulkan, 0, "Unknown GPU"), None);
    }
}
