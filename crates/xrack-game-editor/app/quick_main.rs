//! Keep the relinkable entry point independent of the desktop application.
mod studio_ui_mounts {
    include!(env!("STUDIO_AOT_MOUNTS"));
}

fn main() -> Result<(), String> {
    studio_ui_mounts::install()?;
    studio_host::run(env!("STUDIO_AOT_TABLE"))
}
