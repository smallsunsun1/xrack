//! Compile the same fixture as the production AOT rule without the optimization
//! pipeline. Keep this escape hatch out of the shipping driver.
use xrack_compiler::{codegen, mlir, parse, select_components};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("missing probe path")?;
    let source = std::fs::read_to_string(&path)?;
    let mut doc = parse(&source).map_err(|errors| format!("{errors:?}"))?;
    select_components(&mut doc, &["PropertyEffectProbe", "TableWorkload"])?;
    let raw = mlir::lower_module(&doc, &path).map_err(|errors| format!("{errors:?}"))?;
    raw.verify()?;
    assert!(!raw.has_visual_cache_plan());
    println!("{}", codegen::generate(&raw)?);
    Ok(())
}
