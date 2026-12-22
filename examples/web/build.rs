fn main() -> std::io::Result<()> {
    xrack_build::compile("../../templates/rust/ui/counter.xr")?;
    if cfg!(feature = "scene") {
        xrack_build::compile_group("scene.xr", "scene", &["Ring"])?;
    }
    Ok(())
}
