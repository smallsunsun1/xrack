//! Keep the relinkable entry point independent of the desktop application.

mod studio_ui_mounts {
    include!(env!("STUDIO_AOT_MOUNTS"));
}

fn main() -> Result<(), String> {
    #[cfg(xrack_windows_allocator)]
    let (libraries, metadata) = (
        xrack_windows_allocator::PLAYER_LIBRARIES,
        &[xrack_windows_allocator::PLAYER_NOTICE][..],
    );
    #[cfg(not(xrack_windows_allocator))]
    let (libraries, metadata) = (&[][..], &[][..]);
    studio_ui_mounts::install()?;
    studio_host::run(env!("STUDIO_AOT_TABLE"), libraries, metadata)
}
