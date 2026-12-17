//! Hardware description for the optional compiler and feedback selectors.
use xrg_plans::graph::cost::{Device, Memory};
pub(super) fn profile(device: &wgpu::Device) -> Device {
    let info = device.adapter_info();
    let limits = device.limits();
    let memory = match info.device_type {
        wgpu::DeviceType::Cpu => Memory::Software,
        _ if info.transient_saves_memory == Some(true) => Memory::Tile,
        wgpu::DeviceType::DiscreteGpu => Memory::Discrete,
        wgpu::DeviceType::IntegratedGpu => Memory::Unified,
        _ => Memory::Unknown,
    };
    Device {
        memory,
        shared: limits.max_compute_workgroup_storage_size,
        lanes: limits.max_compute_invocations_per_workgroup,
        wave: if info.subgroup_min_size == info.subgroup_max_size {
            info.subgroup_min_size
        } else {
            0
        },
    }
}
