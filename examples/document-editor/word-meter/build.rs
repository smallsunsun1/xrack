fn main() -> std::io::Result<()> {
    xrack_build::export_items(xrack_build::item_source!("src/lib.rs"))?;
    Ok(())
}
