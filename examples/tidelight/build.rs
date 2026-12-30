fn main() -> std::io::Result<()> {
    println!("cargo::rustc-check-cfg=cfg(xrack_bazel)");
    xrack_build::compile("tidelight.xr")
}
