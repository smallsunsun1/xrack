//! Compile the intrinsic declarations for the live scene. Cargo runs this
//! file as a build script. Bazel builds it as a host tool with one output.
use std::{env, error::Error, fs, path::PathBuf};

mod schema;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let output = if let Some(path) = env::args_os().nth(1) {
        PathBuf::from(path)
    } else {
        let path = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo OUT_DIR")?)
            .join("item_properties.rs");
        println!("cargo:rerun-if-changed=build.rs");
        println!("cargo:rerun-if-changed=schema");
        println!("cargo:rustc-env=XRACK_ITEM_SCHEMA={}", path.display());
        path
    };
    fs::write(output, schema::generate()?)?;
    Ok(())
}
