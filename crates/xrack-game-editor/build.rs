fn main() -> std::io::Result<()> {
    #[cfg(feature = "desktop")]
    xrack_build::compile_group("ui/studio.xr", "studio", &["Studio"])?;
    Ok(())
}
