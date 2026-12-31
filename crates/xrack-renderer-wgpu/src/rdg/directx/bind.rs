//! One descriptor table for bounded buffer and texture views. Uniform
//! blocks use root CBVs. The sampler index upload is immutable for the
//! lifetime of the matching command list.
use super::*;

fn address(v: wgpu::AddressMode) -> D3D12_TEXTURE_ADDRESS_MODE {
    match v {
        wgpu::AddressMode::ClampToEdge => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        wgpu::AddressMode::Repeat => D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        wgpu::AddressMode::MirrorRepeat => D3D12_TEXTURE_ADDRESS_MODE_MIRROR,
        wgpu::AddressMode::ClampToBorder => D3D12_TEXTURE_ADDRESS_MODE_BORDER,
    }
}
fn sampler(s: &wgpu::SamplerDescriptor<'_>) -> Result<D3D12_SAMPLER_DESC, String> {
    let min = i32::from(s.min_filter == wgpu::FilterMode::Linear);
    let mag = i32::from(s.mag_filter == wgpu::FilterMode::Linear);
    let mip = i32::from(s.mipmap_filter == wgpu::MipmapFilterMode::Linear);
    Ok(D3D12_SAMPLER_DESC {
        Filter: if s.anisotropy_clamp > 1 {
            if s.compare.is_some() {
                D3D12_FILTER_COMPARISON_ANISOTROPIC
            } else {
                D3D12_FILTER_ANISOTROPIC
            }
        } else {
            D3D12_FILTER((min << 4) | (mag << 2) | mip | (i32::from(s.compare.is_some()) << 7))
        },
        BorderColor: match s.border_color {
            Some(wgpu::SamplerBorderColor::OpaqueBlack) => [0., 0., 0., 1.],
            Some(wgpu::SamplerBorderColor::OpaqueWhite) => [1.; 4],
            _ => [0.; 4],
        },
        AddressU: address(s.address_mode_u),
        AddressV: address(s.address_mode_v),
        AddressW: address(s.address_mode_w),
        MinLOD: s.lod_min_clamp,
        MaxLOD: s.lod_max_clamp,
        MaxAnisotropy: u32::from(s.anisotropy_clamp),
        ComparisonFunc: match s.compare.unwrap_or(wgpu::CompareFunction::Always) {
            wgpu::CompareFunction::Never => D3D12_COMPARISON_FUNC_NEVER,
            wgpu::CompareFunction::Less => D3D12_COMPARISON_FUNC_LESS,
            wgpu::CompareFunction::Equal => D3D12_COMPARISON_FUNC_EQUAL,
            wgpu::CompareFunction::LessEqual => D3D12_COMPARISON_FUNC_LESS_EQUAL,
            wgpu::CompareFunction::Greater => D3D12_COMPARISON_FUNC_GREATER,
            wgpu::CompareFunction::NotEqual => D3D12_COMPARISON_FUNC_NOT_EQUAL,
            wgpu::CompareFunction::GreaterEqual => D3D12_COMPARISON_FUNC_GREATER_EQUAL,
            wgpu::CompareFunction::Always => D3D12_COMPARISON_FUNC_ALWAYS,
        },
        ..Default::default()
    })
}
pub(super) struct Samplers {
    heap: ID3D12DescriptorHeap,
    indices: ID3D12Resource,
}
impl Samplers {
    fn create(
        d: &ID3D12Device,
        descs: &[wgpu::SamplerDescriptor<'static>],
    ) -> Result<Self, String> {
        let entries = descs.iter().map(sampler).collect::<Result<Vec<_>, _>>()?;
        if entries.is_empty() || entries.len() > 16 {
            return Err("invalid sampler table".into());
        }
        let props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_UPLOAD,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
        let data = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 4 * entries.len() as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        // SAFETY: Naga addresses a 2048-entry heap via a fixed index for
        // each sampler. Populate unused descriptors too for tier-one devices.
        unsafe {
            let mut upload: Option<ID3D12Resource> = None;
            d.CreateCommittedResource(
                &props,
                D3D12_HEAP_FLAG_NONE,
                &data,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut upload,
            )
            .map_err(error)?;
            let indices = upload.ok_or("no sampler index storage")?;
            let mut ptr = std::ptr::null_mut();
            indices
                .Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))
                .map_err(error)?;
            if ptr.is_null() {
                indices.Unmap(0, None);
                return Err("sampler index mapping failed".into());
            }
            for i in 0..entries.len() {
                ptr.cast::<u32>().add(i).write(i as u32);
            }
            indices.Unmap(0, None);
            let ty = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
            let heap = d
                .CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: ty,
                    NumDescriptors: 2048,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(error)?;
            let first = heap.GetCPUDescriptorHandleForHeapStart();
            let stride = d.GetDescriptorHandleIncrementSize(ty) as usize;
            for i in 0..2048 {
                d.CreateSampler(
                    entries.get(i).unwrap_or(&entries[0]),
                    D3D12_CPU_DESCRIPTOR_HANDLE {
                        ptr: first.ptr + i * stride,
                    },
                );
            }
            Ok(Self { heap, indices })
        }
    }
}
struct Transition {
    resource: ID3D12Resource,
    enter: Option<(D3D12_RESOURCE_STATES, D3D12_RESOURCE_BARRIER_FLAGS)>,
    exit: Option<(D3D12_RESOURCE_STATES, D3D12_RESOURCE_BARRIER_FLAGS)>,
    during: D3D12_RESOURCE_STATES,
}

pub(super) struct Table {
    // CPU handles used by clear commands point into this heap.
    _host: ID3D12DescriptorHeap,
    visible: ID3D12DescriptorHeap,
    samplers: Option<Arc<Samplers>>,
    uniforms: Vec<u64>,
    states: Vec<Transition>,
    clear: Vec<(
        D3D12_GPU_DESCRIPTOR_HANDLE,
        D3D12_CPU_DESCRIPTOR_HANDLE,
        ID3D12Resource,
        bool,
    )>,
}
impl Table {
    pub fn create(lane: &Lane, views: &[View], layout: compiler::Layout) -> Result<Self, String> {
        let d = &lane.device;
        let count = layout.writes + layout.reads;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let heap = |flags| {
            unsafe {
                d.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: count,
                    Flags: flags,
                    NodeMask: 0,
                })
            }
            .map_err(error)
        };
        let host = heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE)?;
        let visible = heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)?;
        let mut states = Vec::<Transition>::new();
        let mut uniforms = Vec::new();
        let mut clear = Vec::new();
        let handles = count + layout.uniforms;
        let samplers = if layout.samplers != 0 {
            let state = views[handles as usize..]
                .iter()
                .map(|v| match v {
                    View::Sampler(s) => Ok(s.clone()),
                    _ => Err("invalid sampler table"),
                })
                .collect::<Result<Vec<_>, _>>()?;
            Some(
                lane.samplers
                    .prepare(&state, || Samplers::create(d, &state))?,
            )
        } else {
            None
        };
        // SAFETY: views refer to private, fully initialized resources. The
        // signature checks all UAVs, then SRVs, uniforms and samplers.
        // Retain each resource and both descriptor heaps until retirement.
        unsafe {
            let base = host.GetCPUDescriptorHandleForHeapStart();
            let gpu = visible.GetGPUDescriptorHandleForHeapStart();
            let stride = d.GetDescriptorHandleIncrementSize(kind) as usize;
            for (i, view) in views.iter().take(handles as usize).enumerate() {
                let dst = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: base.ptr + i * stride,
                };
                let (resource, before, during) = match view {
                    View::Buffer(b, access) => {
                        let raw = b
                            .as_hal::<Dx12>()
                            .ok_or("missing DX12 buffer")?
                            .raw_resource()
                            .clone();
                        let words =
                            u32::try_from(b.size() / 4).map_err(|_| "oversized compute view")?;
                        if *access == Access::Uniform {
                            let ptr = raw.GetGPUVirtualAddress();
                            if ptr == 0 || ptr % 256 != 0 {
                                return Err("unaligned compute uniform".into());
                            }
                            uniforms.push(ptr);
                        } else if i < layout.writes as usize {
                            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                                Format: DXGI_FORMAT_R32_TYPELESS,
                                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                                    Buffer: D3D12_BUFFER_UAV {
                                        NumElements: words,
                                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                                        ..Default::default()
                                    },
                                },
                            };
                            d.CreateUnorderedAccessView(
                                &raw,
                                None::<&ID3D12Resource>,
                                Some(&desc),
                                dst,
                            );
                            if *access == Access::StorageWrite {
                                clear.push((
                                    D3D12_GPU_DESCRIPTOR_HANDLE {
                                        ptr: gpu.ptr + (i * stride) as u64,
                                    },
                                    dst,
                                    raw.clone(),
                                    false,
                                ));
                            }
                        } else {
                            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                                Format: DXGI_FORMAT_R32_TYPELESS,
                                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                    Buffer: D3D12_BUFFER_SRV {
                                        NumElements: words,
                                        Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                                        ..Default::default()
                                    },
                                },
                            };
                            d.CreateShaderResourceView(&raw, Some(&desc), dst);
                        }
                        (
                            raw,
                            D3D12_RESOURCE_STATE_COMMON,
                            if *access == Access::Uniform {
                                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER
                            } else if i < layout.writes as usize {
                                D3D12_RESOURCE_STATE_UNORDERED_ACCESS
                            } else {
                                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
                            },
                        )
                    }
                    View::Image(t, _, _, moves, dim) => {
                        let raw = t
                            .as_hal::<Dx12>()
                            .ok_or("missing DX12 image")?
                            .raw_resource()
                            .clone();
                        let format = match t.format() {
                            wgpu::TextureFormat::Depth32Float => DXGI_FORMAT_R32_FLOAT,
                            wgpu::TextureFormat::Depth16Unorm => DXGI_FORMAT_R16_UNORM,
                            other => crate::rdg::heap::formats::dx12(other, false)?,
                        };
                        let array = *dim == wgpu::TextureViewDimension::D2Array;
                        let layers = t.depth_or_array_layers();
                        let levels = t.mip_level_count();
                        if i < layout.writes as usize {
                            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                                Format: format,
                                ViewDimension: if array {
                                    D3D12_UAV_DIMENSION_TEXTURE2DARRAY
                                } else {
                                    D3D12_UAV_DIMENSION_TEXTURE2D
                                },
                                Anonymous: if array {
                                    D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                                        Texture2DArray: D3D12_TEX2D_ARRAY_UAV {
                                            ArraySize: layers,
                                            ..Default::default()
                                        },
                                    }
                                } else {
                                    D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                                        Texture2D: D3D12_TEX2D_UAV::default(),
                                    }
                                },
                            };
                            d.CreateUnorderedAccessView(
                                &raw,
                                None::<&ID3D12Resource>,
                                Some(&desc),
                                dst,
                            );
                            if moves.initialize {
                                let float = matches!(
                                    t.format().sample_type(None, None),
                                    Some(wgpu::TextureSampleType::Float { .. })
                                );
                                clear.push((
                                    D3D12_GPU_DESCRIPTOR_HANDLE {
                                        ptr: gpu.ptr + (i * stride) as u64,
                                    },
                                    dst,
                                    raw.clone(),
                                    float,
                                ));
                            }
                        } else {
                            use wgpu::TextureViewDimension as D;
                            let (dimension, fields) = match dim {
                                D::D2 => (
                                    D3D12_SRV_DIMENSION_TEXTURE2D,
                                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                        Texture2D: D3D12_TEX2D_SRV {
                                            MipLevels: levels,
                                            ..Default::default()
                                        },
                                    },
                                ),
                                D::D2Array => (
                                    D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                        Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                                            MipLevels: levels,
                                            ArraySize: layers,
                                            ..Default::default()
                                        },
                                    },
                                ),
                                D::Cube => (
                                    D3D12_SRV_DIMENSION_TEXTURECUBE,
                                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                        TextureCube: D3D12_TEXCUBE_SRV {
                                            MipLevels: levels,
                                            ..Default::default()
                                        },
                                    },
                                ),
                                D::CubeArray => (
                                    D3D12_SRV_DIMENSION_TEXTURECUBEARRAY,
                                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                        TextureCubeArray: D3D12_TEXCUBE_ARRAY_SRV {
                                            MipLevels: levels,
                                            NumCubes: layers / 6,
                                            ..Default::default()
                                        },
                                    },
                                ),
                                _ => return Err("unsupported native texture view".into()),
                            };
                            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                                Format: format,
                                ViewDimension: dimension,
                                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                                Anonymous: fields,
                            };
                            d.CreateShaderResourceView(&raw, Some(&desc), dst);
                        }
                        // Textures do not decay to COMMON. Restore COPY_DEST
                        // exactly as left by the tracked handoff encoder.
                        (
                            raw,
                            D3D12_RESOURCE_STATE_COPY_DEST,
                            if i < layout.writes as usize {
                                D3D12_RESOURCE_STATE_UNORDERED_ACCESS
                            } else {
                                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
                            },
                        )
                    }
                    _ => return Err("invalid descriptor range".into()),
                };
                if !states.iter().any(|s| s.resource == resource) {
                    let change = |v: &crate::rdg::overlap::image::Change, flag| {
                        let state = match v.peer {
                            Access::CopyDst => D3D12_RESOURCE_STATE_COPY_DEST,
                            Access::Sample => D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                            _ => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        };
                        (
                            state,
                            if v.split {
                                flag
                            } else {
                                D3D12_RESOURCE_BARRIER_FLAG_NONE
                            },
                        )
                    };
                    let (enter, exit) = if let View::Image(_, _, _, moves, _) = view {
                        (
                            moves
                                .enter
                                .as_ref()
                                .map(|c| change(c, D3D12_RESOURCE_BARRIER_FLAG_END_ONLY)),
                            moves
                                .exit
                                .as_ref()
                                .map(|c| change(c, D3D12_RESOURCE_BARRIER_FLAG_BEGIN_ONLY)),
                        )
                    } else {
                        let plain = Some((before, D3D12_RESOURCE_BARRIER_FLAG_NONE));
                        (plain, plain)
                    };
                    states.push(Transition {
                        resource,
                        enter,
                        during,
                        exit,
                    });
                }
            }
            d.CopyDescriptorsSimple(
                count,
                visible.GetCPUDescriptorHandleForHeapStart(),
                base,
                kind,
            );
        }
        Ok(Self {
            _host: host,
            visible,
            samplers,
            uniforms,
            states,
            clear,
        })
    }
    pub fn begin(&self, list: &ID3D12GraphicsCommandList, root: &ID3D12RootSignature) {
        // SAFETY: the table and root signature use the same flattened layout.
        unsafe {
            let gpu = self.visible.GetGPUDescriptorHandleForHeapStart();
            let mut heaps = vec![Some(self.visible.clone())];
            if let Some(s) = &self.samplers {
                heaps.push(Some(s.heap.clone()));
            }
            list.SetDescriptorHeaps(&heaps);
            list.SetComputeRootSignature(root);
            list.SetComputeRootDescriptorTable(0, gpu);
            for (i, &address) in self.uniforms.iter().enumerate() {
                list.SetComputeRootConstantBufferView(1 + i as u32, address)
            }
            if let Some(s) = &self.samplers {
                let base = 1 + self.uniforms.len() as u32;
                list.SetComputeRootShaderResourceView(base, s.indices.GetGPUVirtualAddress());
                list.SetComputeRootDescriptorTable(
                    base + 1,
                    s.heap.GetGPUDescriptorHandleForHeapStart(),
                );
            }
            for s in &self.states {
                if let Some((from, flag)) = s.enter {
                    transition(list, &s.resource, from, s.during, flag)
                }
            }
            if !self.clear.is_empty() {
                for (visible, host, resource, float) in &self.clear {
                    if *float {
                        list.ClearUnorderedAccessViewFloat(
                            *visible,
                            *host,
                            resource,
                            &[0.; 4],
                            &[],
                        );
                    } else {
                        list.ClearUnorderedAccessViewUint(*visible, *host, resource, &[0; 4], &[]);
                    }
                }
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                }]);
            }
        }
    }
    pub fn end(&self, list: &ID3D12GraphicsCommandList) {
        for s in &self.states {
            if let Some((to, flag)) = s.exit {
                transition(list, &s.resource, s.during, to, flag)
            }
        }
    }
}
