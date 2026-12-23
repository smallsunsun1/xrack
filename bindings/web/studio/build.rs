fn main() -> std::io::Result<()> {
    // Unoptimized viewport construction and large generated state machines can
    // exhaust the default WebAssembly stack before a surface is mounted.
    println!("cargo:rustc-link-arg=-zstack-size=8388608");
    xrack_build::compile_group(
        "../../../crates/xrack-game-editor/player/viewport.xr",
        "viewport",
        &["StudioPlayer"],
    )
}
