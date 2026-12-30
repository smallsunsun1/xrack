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

fn lower(wgsl: &str, inputs: u32) -> Result<ID3DBlob, String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string(wgsl))?;
    let mut options = hlsl::Options {
        fake_missing_bindings: false,
        ..Default::default()
    };
    for binding in 0..=inputs {
        // The first range contains u0. The second begins at t0.
        options.binding_map.insert(
            naga::ResourceBinding { group: 0, binding },
            hlsl::BindTarget {
                register: binding.saturating_sub(1),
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
        .write(&module, &info, None)
        .map_err(|e| e.to_string())?;
    let entry = reflection
        .entry_point_names
        .pop()
        .ok_or("no DX12 entry")?
        .map_err(|e| e.to_string())?;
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
    code.ok_or_else(|| "DX12 compiler produced no program".to_owned())
}

pub(super) fn build(
    device: &ID3D12Device,
    source: &str,
    inputs: u32,
) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
    let code = lower(source, inputs)?;
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
        NumDescriptors: 1,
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
            OffsetInDescriptorsFromTableStart: 1,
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
    let root = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: 1,
        pParameters: &param,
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
            pShaderBytecode: bytes(&code).as_ptr().cast(),
            BytecodeLength: bytes(&code).len(),
        },
        ..Default::default()
    };
    let pipeline = unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    unsafe { ManuallyDrop::drop(&mut desc.pRootSignature) };
    Ok((signature, pipeline.map_err(error)?))
}
