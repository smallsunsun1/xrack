//! Compile with the same dynamic compiler as the graphics device. Never
//! load a second compiler from disk, or require DXC on an FXC machine.
use super::error;
use libloading::os::windows::Library;
use windows::{
    Win32::Graphics::Direct3D::Dxc::{
        CLSID_DxcCompiler, DXC_CP_UTF8, DxcBuffer, IDxcCompiler3, IDxcResult,
    },
    core::{GUID, HRESULT, Interface, PCWSTR, w},
};

pub(super) fn current() -> Option<Library> {
    let path = match wgpu::Dx12Compiler::from_env().unwrap_or_default() {
        wgpu::Dx12Compiler::DynamicDxc { dxc_path } => dxc_path,
        wgpu::Dx12Compiler::Auto => "dxcompiler.dll".into(),
        _ => return None,
    };
    Library::open_already_loaded(path).ok()
}

/// Keep all COM objects within the borrow of the loaded compiler. Device
/// creation retains only a copy of its bytecode.
pub(super) fn compile(library: &Library, source: &str, entry: &str) -> Result<Vec<u8>, String> {
    type Create =
        unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
    let mut instance = std::ptr::null_mut();
    // SAFETY: DxcCreateInstance has this ABI. Request exactly the compiler
    // interface that takes a UTF-8 buffer and an array of UTF-16 arguments.
    let compiler = unsafe {
        let create = library
            .get::<Create>(b"DxcCreateInstance\0")
            .map_err(|e| e.to_string())?;
        create(&CLSID_DxcCompiler, &IDxcCompiler3::IID, &mut instance)
            .ok()
            .map_err(error)?;
        if instance.is_null() {
            return Err("DXC returned no compiler".into());
        }
        IDxcCompiler3::from_raw(instance)
    };
    let name = entry.encode_utf16().chain([0]).collect::<Vec<_>>();
    let args = [
        w!("-E"),
        PCWSTR(name.as_ptr()),
        w!("-T"),
        w!("cs_6_0"),
        w!("-HV"),
        w!("2018"),
        w!("-Ges"),
        w!("-no-warnings"),
    ];
    let input = DxcBuffer {
        Ptr: source.as_ptr().cast(),
        Size: source.len(),
        Encoding: DXC_CP_UTF8.0,
    };
    // SAFETY: all input data and arguments outlive the synchronous call.
    // The source comes exclusively from our Naga writer. Includes are disabled.
    let result: IDxcResult =
        unsafe { compiler.Compile(&input, Some(&args), None) }.map_err(error)?;
    // SAFETY: the result owns the output blob throughout the copy.
    unsafe {
        result.GetStatus().map_err(error)?.ok().map_err(error)?;
        let shader = result.GetResult().map_err(error)?;
        let data = shader.GetBufferPointer().cast::<u8>();
        let size = shader.GetBufferSize();
        if data.is_null() || size == 0 || size > isize::MAX as usize {
            return Err("invalid DXC output".into());
        }
        Ok(std::slice::from_raw_parts(data, size).to_vec())
    }
}
