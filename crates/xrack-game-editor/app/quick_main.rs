//! Keep the relinkable entry point independent of the desktop application.
#[cfg(xrack_windows_allocator)]
use xrack_windows_allocator as _;

mod studio_ui_mounts {
    include!(env!("STUDIO_AOT_MOUNTS"));
}

fn main() -> Result<(), String> {
    studio_ui_mounts::install()?;
    studio_host::run(env!("STUDIO_AOT_TABLE"))
}
