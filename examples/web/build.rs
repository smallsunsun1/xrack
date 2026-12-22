fn main() -> std::io::Result<()> {
    xrack_build::compile_group(
        "../../templates/rust/ui/counter.xr",
        "counter",
        &["Counter"],
    )?;
    if cfg!(feature = "sdk") {
        xrack_build::compile_web("../../bindings/host_probe.xr")?;
    }
    if cfg!(all(feature = "scene", feature = "sdk")) {
        xrack_build::compile_web_group("../beacon-relay/relay.xr", "relay")?;
    }
    if cfg!(feature = "scene") {
        xrack_build::compile_group("scene.xr", "scene", &["Ring"])?;
    }
    Ok(())
}
