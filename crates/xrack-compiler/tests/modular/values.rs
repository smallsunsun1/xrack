//! Exercise an unchanged native implementation with updated literal data.
use std::{fs, path::Path};
use xrack_compiler::aot::{Options, compile_with_values};

#[test]
fn another_value_table_drives_the_existing_native_window() -> Result<(), Box<dyn std::error::Error>>
{
    let root = Path::new("crates/xrack-compiler/tests/modular");
    let declared = fs::read(root.join("late.rs.values.json"))?;
    assert_eq!(serde_json::to_vec(late_values::VALUES)?, declared);
    let path = root.join("main.xr");
    let source = fs::read_to_string(&path)?.replace("count: 20;", "count: 25;");
    let declarations = ["left=left.xr", "right=right.xr", "panel:left=panel.xr"].map(|s| {
        let (unit, name) = s.split_once('=').unwrap();
        format!("{unit}={}", root.join(name).display())
    });
    let program = compile_with_values(
        &source,
        path.to_str().ok_or("Invalid path")?,
        None,
        None,
        &Options {
            component: "Example",
            prefix: "late",
            units: &declarations,
            budget: 0,
            panel_shards: None,
            pack: None,
        },
        true,
    )?;
    let values = program
        .outputs(Path::new("late.rs"))?
        .values
        .ok_or("Missing literals")?
        .1;
    assert_ne!(declared, values);
    late_mounts::install()?;
    assert!(late::install_aot_data(vec![]).is_err());
    late::install_aot_data(serde_json::from_slice(&values)?)?;
    let app = late::Example::new();
    assert_eq!(app.get_count(), 25);
    assert_eq!(app.get_answer(), 50);
    Ok(())
}
