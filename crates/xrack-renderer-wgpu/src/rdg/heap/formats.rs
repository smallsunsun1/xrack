//! Matching API formats for placed images. Eligibility still requires all
//! usage bits, a supported sample count and native allocation requirements.
use wgpu::TextureFormat as T;
macro_rules! formats {
    ($($ty:ident => $vk:ident, $dx:ident;)+) => {
        pub(in crate::rdg) fn supported(t:T)->bool{
            matches!(t,$(T::$ty)|+)
        }

        #[cfg(all(target_arch="x86_64",any(target_os="windows",target_os="linux")))]
        pub(in crate::rdg) fn vulkan(t:T)->Result<ash::vk::Format,String>{
            match t{
                $(T::$ty=>Ok(ash::vk::Format::$vk),)+
                _=>Err("unsupported Vulkan alias view".into()),
            }
        }
        #[cfg(all(target_arch="x86_64",target_os="windows"))]
        pub(in crate::rdg) fn dx12(t:T,sampled:bool)->Result<windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,String>{
            use windows::Win32::Graphics::Dxgi::Common::*;
            match t{
                T::Depth16Unorm if sampled=>Ok(DXGI_FORMAT_R16_TYPELESS),
                T::Depth32Float if sampled=>Ok(DXGI_FORMAT_R32_TYPELESS),
                $(T::$ty=>Ok($dx),)+
                _=>Err("unsupported DX12 alias view".into())
            }
        }
    };
}
formats! {
    R8Unorm => R8_UNORM, DXGI_FORMAT_R8_UNORM;
    R8Snorm => R8_SNORM, DXGI_FORMAT_R8_SNORM;
    R8Uint => R8_UINT, DXGI_FORMAT_R8_UINT;
    R8Sint => R8_SINT, DXGI_FORMAT_R8_SINT;
    R16Uint => R16_UINT, DXGI_FORMAT_R16_UINT;
    R16Sint => R16_SINT, DXGI_FORMAT_R16_SINT;
    R16Unorm => R16_UNORM, DXGI_FORMAT_R16_UNORM;
    R16Snorm => R16_SNORM, DXGI_FORMAT_R16_SNORM;
    R16Float => R16_SFLOAT, DXGI_FORMAT_R16_FLOAT;
    Rg8Unorm => R8G8_UNORM, DXGI_FORMAT_R8G8_UNORM;
    Rg8Snorm => R8G8_SNORM, DXGI_FORMAT_R8G8_SNORM;
    Rg8Uint => R8G8_UINT, DXGI_FORMAT_R8G8_UINT;
    Rg8Sint => R8G8_SINT, DXGI_FORMAT_R8G8_SINT;
    R32Uint => R32_UINT, DXGI_FORMAT_R32_UINT;
    R32Sint => R32_SINT, DXGI_FORMAT_R32_SINT;
    R32Float => R32_SFLOAT, DXGI_FORMAT_R32_FLOAT;
    Rg16Uint => R16G16_UINT, DXGI_FORMAT_R16G16_UINT;
    Rg16Sint => R16G16_SINT, DXGI_FORMAT_R16G16_SINT;
    Rg16Float => R16G16_SFLOAT, DXGI_FORMAT_R16G16_FLOAT;
    Rg16Unorm => R16G16_UNORM, DXGI_FORMAT_R16G16_UNORM;
    Rg16Snorm => R16G16_SNORM, DXGI_FORMAT_R16G16_SNORM;
    Rgba8Unorm => R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM;
    Rgba8UnormSrgb => R8G8B8A8_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    Rgba8Snorm => R8G8B8A8_SNORM, DXGI_FORMAT_R8G8B8A8_SNORM;
    Rgba8Uint => R8G8B8A8_UINT, DXGI_FORMAT_R8G8B8A8_UINT;
    Rgba8Sint => R8G8B8A8_SINT, DXGI_FORMAT_R8G8B8A8_SINT;
    Bgra8Unorm => B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM;
    Bgra8UnormSrgb => B8G8R8A8_SRGB, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
    Rgb10a2Unorm => A2B10G10R10_UNORM_PACK32, DXGI_FORMAT_R10G10B10A2_UNORM;
    Rgb10a2Uint => A2B10G10R10_UINT_PACK32, DXGI_FORMAT_R10G10B10A2_UINT;
    Rg11b10Ufloat => B10G11R11_UFLOAT_PACK32, DXGI_FORMAT_R11G11B10_FLOAT;
    Rg32Uint => R32G32_UINT, DXGI_FORMAT_R32G32_UINT;
    Rg32Sint => R32G32_SINT, DXGI_FORMAT_R32G32_SINT;
    Rg32Float => R32G32_SFLOAT, DXGI_FORMAT_R32G32_FLOAT;
    Rgba16Uint => R16G16B16A16_UINT, DXGI_FORMAT_R16G16B16A16_UINT;
    Rgba16Sint => R16G16B16A16_SINT, DXGI_FORMAT_R16G16B16A16_SINT;
    Rgba16Unorm => R16G16B16A16_UNORM, DXGI_FORMAT_R16G16B16A16_UNORM;
    Rgba16Snorm => R16G16B16A16_SNORM, DXGI_FORMAT_R16G16B16A16_SNORM;
    Rgba16Float => R16G16B16A16_SFLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT;
    Rgba32Uint => R32G32B32A32_UINT, DXGI_FORMAT_R32G32B32A32_UINT;
    Rgba32Sint => R32G32B32A32_SINT, DXGI_FORMAT_R32G32B32A32_SINT;
    Rgba32Float => R32G32B32A32_SFLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT;
    Depth32Float => D32_SFLOAT, DXGI_FORMAT_D32_FLOAT;
    Depth16Unorm => D16_UNORM, DXGI_FORMAT_D16_UNORM;
}
