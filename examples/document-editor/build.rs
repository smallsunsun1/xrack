fn main() -> std::io::Result<()> {
    println!("cargo::rustc-check-cfg=cfg(xrack_bazel)");
    // The debug offscreen renderer can exceed the default Windows executable
    // stack before the first frame, even for a text-only file.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let flag = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            "-Wl,--stack,16777216"
        } else {
            "/STACK:16777216"
        };
        println!("cargo::rustc-link-arg-bin=xrack-document-editor={flag}");
    }
    xrack_build::compile("editor.xr")
}
