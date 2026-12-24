fn main() -> std::io::Result<()> {
    xrack_build::export_package(xrack_build::item_source!("src/lib.rs"))?;
    Ok(())
}
