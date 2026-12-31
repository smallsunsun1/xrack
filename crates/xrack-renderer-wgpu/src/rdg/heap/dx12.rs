//! DX12 placed render targets. Every activation has an aliasing barrier,
//! followed by the graph's clear. Old owners never return to wgpu after
//! their final transition to COMMON.
use super::*;
use std::mem::ManuallyDrop;
use wgpu::hal::api::Dx12;
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::{GUID, Interface},
};

fn error(e: windows::core::Error) -> String {
    format!("DX12 transient placement: {e}")
}
fn descriptor(image: Image) -> Result<D3D12_RESOURCE_DESC, String> {
    let sampled = image.usage.contains(wgpu::TextureUsages::TEXTURE_BINDING);
    let flags = if image.format.is_depth_stencil_format() {
        let mut f = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        if !sampled {
            f |= D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE;
        }
        f
    } else if image.usage.contains(wgpu::TextureUsages::STORAGE_BINDING) {
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
    } else {
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
    };
    Ok(D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(image.size.width),
        Height: image.size.height,
        DepthOrArraySize: u16::try_from(image.size.depth_or_array_layers)
            .map_err(|_| "too many DX12 array layers")?,
        MipLevels: u16::try_from(image.mips).map_err(|_| "too many DX12 mips")?,
        Format: formats::dx12(image.format, sampled)?,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: image.samples,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: flags,
        ..Default::default()
    })
}

pub(super) fn allocate(
    device: &wgpu::Device,
    plan: &Plan,
    images: &[Image],
    budget: Option<u64>,
    pool: &Pool,
) -> Result<PlacementResult, String> {
    // SAFETY: the borrowed device stays private to this allocator. Cloning
    // the COM interfaces releases the HAL guard before further wgpu calls.
    let (d, queue) = {
        let hal = unsafe { device.as_hal::<Dx12>() }.ok_or("DX12 device unavailable")?;
        (hal.raw_device().clone(), hal.raw_queue().clone())
    };
    let mut requirements = Vec::new();
    for &image in images {
        let desc = descriptor(image)?;
        let info = unsafe { d.GetResourceAllocationInfo(0, &[desc]) };
        requirements.push(Requirement {
            image,
            bytes: info.SizeInBytes,
            offset: 0,
            alignment: if image.samples > 1 {
                info.Alignment
                    .max(u64::from(D3D12_DEFAULT_MSAA_RESOURCE_PLACEMENT_ALIGNMENT))
            } else {
                info.Alignment
            },
            mask: 1,
        });
    }
    let mut placement = Placement::schedule(requirements, plan, budget)?;
    if placement.blocks.is_empty() {
        return PlacementResult::ordinary(plan, budget);
    }
    let mut resources = BTreeMap::new();
    let mut textures = BTreeMap::new();
    let mut initial = Vec::new();
    let mut depths = BTreeSet::new();
    let mut leases = Vec::new();
    for block in placement.blocks {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: block.bytes,
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                CreationNodeMask: 1,
                VisibleNodeMask: 1,
                ..Default::default()
            },
            Alignment: if block.images.iter().any(|r| r.image.samples > 1) {
                u64::from(D3D12_DEFAULT_MSAA_RESOURCE_PLACEMENT_ALIGNMENT)
            } else {
                0
            },
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
        };
        let key = pool::Key {
            bytes: block.bytes,
            class: desc.Alignment,
        };
        let (value, lease, hit) = pool.acquire(key, || {
            let mut heap: Option<ID3D12Heap> = None;
            // SAFETY: every cached heap has the same RT/DS restriction and
            // device. Activate new resources with the initial alias barriers.
            unsafe { d.CreateHeap(&desc, &mut heap) }.map_err(error)?;
            Ok(pool::Block::Dx12(heap.ok_or("missing DX12 heap")?))
        })?;
        let pool::Block::Dx12(heap) = value else {
            return Err("incorrect DX12 heap backend".into());
        };
        if hit {
            placement.report.recycled_bytes += block.bytes;
        }
        leases.push(lease);
        for r in block.images {
            let image = r.image;
            if image.format.is_depth_stencil_format() {
                depths.insert(image.slot);
            }
            if !placement
                .report
                .switches
                .iter()
                .any(|s| s.next == image.slot)
            {
                initial.push(image.slot);
            }
            let desc = descriptor(image)?;
            let mut resource: Option<ID3D12Resource> = None;
            unsafe {
                d.CreatePlacedResource(
                    &heap,
                    r.offset,
                    &desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut resource,
                )
            }
            .map_err(error)?;
            let resource = resource.ok_or("missing DX12 image")?;
            // Keep the heap alive through driver-side deferred destruction
            // of each resource, including the early-encode-error path.
            const HEAP_OWNER: GUID = GUID::from_u128(0x4258b399_6535_463f_97b9_c04502e7f383);
            unsafe { resource.SetPrivateDataInterface(&HEAP_OWNER, &heap) }.map_err(error)?;
            resources.insert(image.slot, resource.clone());
            // SAFETY: matching origin device and description. UNINITIALIZED
            // maps to COMMON. Each activation is followed by a full clear.
            let tex = unsafe {
                wgpu::hal::dx12::Device::texture_from_raw(
                    resource,
                    image.format,
                    wgpu::TextureDimension::D2,
                    image.size,
                    image.mips,
                    image.samples,
                )
            };
            textures.insert(image.slot, unsafe {
                device.create_texture_from_hal::<Dx12>(
                    tex,
                    &image.descriptor(),
                    wgpu::TextureUses::UNINITIALIZED,
                )
            });
        }
    }
    let mut cuts = BTreeSet::from([0]);
    for s in &placement.report.switches {
        cuts.insert(s.acquire);
        if s.split() {
            cuts.insert(s.release + 1);
        }
    }
    let mut lists = BTreeMap::new();
    let allocator: ID3D12CommandAllocator =
        unsafe { d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }.map_err(error)?;
    for cut in cuts {
        // SAFETY: one active command list at a time on a private allocator.
        // All lists and all referenced COM objects retire together.
        let list: ID3D12GraphicsCommandList = unsafe {
            d.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None::<&ID3D12PipelineState>,
            )
        }
        .map_err(error)?;
        if cut == 0 {
            for slot in &initial {
                alias(&list, &resources[slot]);
            }
        }
        for s in &placement.report.switches {
            if s.split() && s.release + 1 == cut {
                transition(
                    &list,
                    &resources[&s.previous],
                    depths.contains(&s.previous),
                    D3D12_RESOURCE_BARRIER_FLAG_BEGIN_ONLY,
                );
            }
            if s.acquire == cut && s.split() {
                transition(
                    &list,
                    &resources[&s.previous],
                    depths.contains(&s.previous),
                    D3D12_RESOURCE_BARRIER_FLAG_END_ONLY,
                );
            }
        }
        // Activate each image exactly once, after all its split transitions
        // have ended. A null predecessor covers partially overwritten ranges
        // and multiple outgoing images. Every new target starts with a clear.
        let activate = placement
            .report
            .switches
            .iter()
            .filter(|s| s.acquire == cut)
            .map(|s| s.next)
            .collect::<BTreeSet<_>>();
        for slot in activate {
            alias(&list, &resources[&slot]);
        }
        unsafe { list.Close() }.map_err(error)?;
        lists.insert(cut, list.cast::<ID3D12CommandList>().map_err(error)?);
    }
    Ok(PlacementResult {
        textures,
        report: placement.report,
        markers: super::Markers::Dx12(Markers {
            activated: std::sync::atomic::AtomicBool::new(false),
            queue,
            lists,
            _resources: resources,
            _allocator: allocator,
            _leases: leases,
        }),
    })
}

fn alias(list: &ID3D12GraphicsCommandList, after: &ID3D12Resource) {
    let mut b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Aliasing: ManuallyDrop::new(D3D12_RESOURCE_ALIASING_BARRIER {
                pResourceBefore: ManuallyDrop::new(None),
                pResourceAfter: ManuallyDrop::new(Some(after.clone())),
            }),
        },
    };
    // SAFETY: active union field is Aliasing. The list consumes the struct
    // synchronously. Release these temporary COM references exactly once.
    unsafe {
        list.ResourceBarrier(std::slice::from_ref(&b));
        let a = &mut *b.Anonymous.Aliasing;
        ManuallyDrop::drop(&mut a.pResourceBefore);
        ManuallyDrop::drop(&mut a.pResourceAfter);
    }
}

fn transition(
    list: &ID3D12GraphicsCommandList,
    resource: &ID3D12Resource,
    depth: bool,
    flag: D3D12_RESOURCE_BARRIER_FLAGS,
) {
    let mut b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: flag,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: if depth {
                    D3D12_RESOURCE_STATE_DEPTH_WRITE
                } else {
                    D3D12_RESOURCE_STATE_RENDER_TARGET
                },
                StateAfter: D3D12_RESOURCE_STATE_COMMON,
            }),
        },
    };
    // SAFETY: active union field is Transition, containing a single temporary
    // COM reference. Release it after the driver records the barrier.
    unsafe {
        list.ResourceBarrier(std::slice::from_ref(&b));
        let t = &mut *b.Anonymous.Transition;
        ManuallyDrop::drop(&mut t.pResource);
    }
}
pub(super) struct Markers {
    activated: std::sync::atomic::AtomicBool,
    queue: ID3D12CommandQueue,
    lists: BTreeMap<usize, ID3D12CommandList>,
    _resources: BTreeMap<usize, ID3D12Resource>,
    _allocator: ID3D12CommandAllocator,
    _leases: Vec<pool::Lease>,
}
impl Markers {
    pub fn submit(
        &self,
        queue: &wgpu::Queue,
        parts: Vec<(usize, wgpu::CommandBuffer)>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        // SAFETY: verify that markers execute on the exact wgpu graphics
        // queue, in order, preceding each consumer's first transition.
        if unsafe { queue.as_hal::<Dx12>() }
            .ok_or("DX12 queue unavailable")?
            .as_raw()
            != &self.queue
        {
            return Err("incorrect DX12 queue".into());
        }
        let mut end = None;
        for (start, commands) in parts {
            // All packets share one heap. Command buffer and worker
            // boundaries can both start at zero, but the initial aliasing
            // barrier must never reactivate the original owners.
            if (start != 0
                || !self
                    .activated
                    .swap(true, std::sync::atomic::Ordering::AcqRel))
                && let Some(list) = self.lists.get(&start)
            {
                unsafe {
                    self.queue.ExecuteCommandLists(&[Some(list.clone())]);
                }
            }
            end = Some(queue.submit([commands]));
        }
        end.ok_or("missing DX12 submission".into())
    }
}
