//! Use the same pinned software adapter for the native GPU regressions on CI.
//! Keep the process-local DLL selection out of other tests and applications.

pub(super) fn warp_worker(case: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let Some(path) = option_env!("XRACK_TEST_WARP_DLL") else {
        return Ok(true);
    };
    use std::process::Command;

    if !std::env::args_os().any(|arg| arg == case) {
        let result = Command::new(std::env::current_exe()?)
            .args(["--exact", case, "--nocapture"])
            .stderr(std::process::Stdio::inherit())
            .output()?;
        let report = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && report.contains("test result: ok. 1 passed"),
            "WARP test {case} failed ({}): {report}",
            result.status
        );
        return Ok(false);
    }
    load_warp(path)?;
    Ok(true)
}

/// Call only in the isolated test process, before creating a DXGI adapter.
pub(super) fn load_warp(path: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    let path = Path::new(path);
    assert!(path.is_absolute() && path.is_file());
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
    }
    // SAFETY: CI supplies the absolute build-time path from a checksum-verified
    // Microsoft package. The DLL stays loaded until this test process exits.
    if unsafe { LoadLibraryW(wide.as_ptr()) }.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
