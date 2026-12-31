//! Lower the same validated WGSL entry used for the serial path. Use a
//! bounded raw UAV descriptor, never an unbounded root GPU address.
use super::*;
use wgpu::naga::{self, back::hlsl};
use windows::Win32::Graphics::Direct3D::{Fxc::D3DCompile, ID3DBlob, ID3DInclude};
use windows::core::{PCSTR, s};

fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: the ID3DBlob owns the immutable bytes for this borrow.
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Layout {
    pub writes: u32,
    pub reads: u32,
    pub uniforms: u32,
    pub samplers: u32,
}
impl Layout {
    pub fn inspect(views: &[View]) -> Result<Self, String> {
        let mut fields = Self::default();
        for v in views {
            match v {
                View::Buffer(_, access) | View::Image(_, _, access, ..)
                    if (access.writes()
                        || matches!(v, View::Image(_, _, Access::StorageRead, ..)))
                        && fields.reads == 0
                        && fields.uniforms == 0
                        && fields.samplers == 0 =>
                {
                    fields.writes += 1
                }
                View::Buffer(_, Access::StorageRead) | View::Image(_, _, Access::Sample, ..)
                    if fields.uniforms == 0 && fields.samplers == 0 =>
                {
                    fields.reads += 1
                }
                View::Buffer(_, Access::Uniform) if fields.samplers == 0 => fields.uniforms += 1,
                View::Sampler(_) => fields.samplers += 1,
                _ => return Err("unordered compute views".into()),
            }
        }
        if !(1..=8).contains(&fields.writes)
            || fields.samplers > 16
            || fields.uniforms > 14
            || fields.reads > 128
        {
            return Err("compute binding limit exceeded".into());
        }
        Ok(fields)
    }
}

fn lower(native: &ComputeCode, layout: Layout) -> Result<Vec<u8>, String> {
    let dxc = dxc::current();
    let module = &native.module;
    let info = &native.info;
    let mut options = hlsl::Options {
        fake_missing_bindings: false,
        shader_model: if dxc.is_some() {
            hlsl::ShaderModel::V6_0
        } else {
            hlsl::ShaderModel::V5_1
        },
        ..Default::default()
    };
    if layout.samplers != 0 {
        options.sampler_heap_target.comparison_samplers.space = 0;
        options.sampler_heap_target.comparison_samplers.register = 2048;
        options.sampler_buffer_binding_map.insert(
            hlsl::SamplerIndexBufferKey { group: 0 },
            hlsl::BindTarget {
                space: 1,
                register: 0,
                ..Default::default()
            },
        );
    }
    // Map each contiguous class to its own HLSL register namespace.
    let classes = [
        layout.writes,
        layout.reads,
        layout.uniforms,
        layout.samplers,
    ];
    for (binding, register) in classes.into_iter().flat_map(|n| 0..n).enumerate() {
        let binding = binding as u32;
        options.binding_map.insert(
            naga::ResourceBinding { group: 0, binding },
            hlsl::BindTarget {
                register,
                restrict_indexing: true,
                ..Default::default()
            },
        );
    }
    let pipeline = hlsl::PipelineOptions {
        entry_point: Some((naga::ShaderStage::Compute, "main".into())),
    };
    let mut text = String::new();
    let mut reflection = hlsl::Writer::new(&mut text, &options, &pipeline)
        .write(module, info, None)
        .map_err(|e| e.to_string())?;
    let entry = reflection
        .entry_point_names
        .pop()
        .ok_or("no DX12 entry")?
        .map_err(|e| e.to_string())?;
    if let Some(library) = dxc {
        return dxc::compile(&library, &text, &entry);
    }
    let symbol = std::ffi::CString::new(entry).map_err(|e| e.to_string())?;
    let mut code = None;
    let mut messages: Option<ID3DBlob> = None;
    // SAFETY: the shader and entry remain valid for the synchronous compiler.
    // The backend only accepts Naga output. File inclusion is disabled.
    unsafe {
        D3DCompile(
            text.as_ptr().cast(),
            text.len(),
            PCSTR::null(),
            None,
            None::<&ID3DInclude>,
            PCSTR(symbol.as_ptr().cast()),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut messages),
        )
    }
    .map_err(|e| {
        messages.as_ref().map_or_else(
            || error(e),
            |msg| String::from_utf8_lossy(bytes(msg)).into_owned(),
        )
    })?;
    let blob = code.ok_or_else(|| "DX12 compiler produced no program".to_owned())?;
    Ok(bytes(&blob).to_vec())
}

pub(super) fn build(
    device: &ID3D12Device,
    native: &ComputeCode,
    layout: Layout,
) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
    let code = lower(native, layout)?;
    let inputs = layout.reads;
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
        NumDescriptors: layout.writes,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    };
    let ranges = [
        range,
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: inputs,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: layout.writes,
        },
    ];
    let param = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1 + u32::from(inputs != 0),
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let mut params = vec![param];
    let address = |kind, index, space| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR {
                ShaderRegister: index,
                RegisterSpace: space,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    for i in 0..layout.uniforms {
        params.push(address(D3D12_ROOT_PARAMETER_TYPE_CBV, i, 0));
    }
    let sampler_range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER,
        NumDescriptors: 2048,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    };
    // Both typed ranges point at the same validated sampler indices.
    let sampler_ranges = [
        sampler_range,
        D3D12_DESCRIPTOR_RANGE {
            BaseShaderRegister: 2048,
            ..sampler_range
        },
    ];
    if layout.samplers > 0 {
        params.push(address(D3D12_ROOT_PARAMETER_TYPE_SRV, 0, 1));
        params.push(D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: sampler_ranges.len() as u32,
                    pDescriptorRanges: sampler_ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        });
    }
    let root = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        ..Default::default()
    };
    let mut blob = None;
    // SAFETY: the parameter and range live through serialization. Both
    // bytecode blobs and the root signature outlive pipeline creation.
    unsafe { D3D12SerializeRootSignature(&root, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None) }
        .map_err(error)?;
    let signature: ID3D12RootSignature =
        unsafe { device.CreateRootSignature(0, bytes(&blob.ok_or("no root signature")?)) }
            .map_err(error)?;
    let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(signature.clone())),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    let pipeline = unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    unsafe { ManuallyDrop::drop(&mut desc.pRootSignature) };
    Ok((signature, pipeline.map_err(error)?))
}
