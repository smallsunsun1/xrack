//! End-to-end preview compilation, including imports and the native MLIR passes.
use std::{collections::BTreeMap, path::PathBuf, time::Instant};
use xrack_compiler::PreviewCompiler;

fn source() -> (String, String) {
    let names: Vec<_> = (0..64).map(|i| format!("Panel{i}")).collect();
    let mut entry = format!("import {{ {} }} from \"panels.xr\";\n", names.join(", "));
    entry.push_str("export component Screen inherits Window {\n");
    let mut panels = String::new();
    for name in names {
        entry.push_str(&format!("  {name} {{}}\n"));
        panels.push_str(&format!(
            "export component {name} inherits Rectangle {{ in property <int> count: 1;\n"
        ));
        for row in 0..12 {
            panels.push_str(&format!(
                " Text {{ text <- Strings.format(\"Row {row}: {{}}\", root.count); }}\n"
            ));
        }
        panels.push_str("}\n");
    }
    entry.push_str("}\n");
    (entry, panels)
}

#[test]
#[ignore = "manual incremental compiler benchmark"]
fn benchmark_preview_edits() -> Result<(), Box<dyn std::error::Error>> {
    let (entry, panels) = source();
    let edited = panels.replacen("count: 1", "count: 2", 1);
    let buffers = |text: &str| BTreeMap::from([(PathBuf::from("panels.xr"), text.to_owned())]);
    let mut compiler = PreviewCompiler::default();
    let start = Instant::now();
    let initial = compiler.prepare(&entry, "screen.xr", buffers(&panels))?;
    let cold = start.elapsed().as_micros();
    let reference = [
        initial.module.to_mlir(),
        PreviewCompiler::default()
            .prepare(&entry, "screen.xr", buffers(&edited))?
            .module
            .to_mlir(),
    ];
    assert_ne!(reference[0], reference[1]);
    for mode in ["unchanged", "one_import_edit"] {
        let mut timings = Vec::new();
        let (mut lowering, mut passes, mut whole) = (0, 0, 0);
        for i in 0..24 {
            let version = usize::from(mode == "one_import_edit" && i % 2 == 0);
            let overlay = buffers([panels.as_str(), edited.as_str()][version]);
            let start = Instant::now();
            let next = compiler.prepare(&entry, "screen.xr", overlay)?;
            timings.push(start.elapsed().as_micros());
            lowering += compiler.reused_lowering().len();
            passes += compiler.reused_component_passes().len();
            whole += usize::from(compiler.reused_optimization());
            assert_eq!(next.module.to_mlir(), reference[version]);
        }
        timings.sort_unstable();
        assert!(lowering > 0);
        match mode {
            "unchanged" => assert_eq!((whole, passes), (24, 0)),
            _ => {
                assert_eq!(whole, 0);
                assert!(passes >= 23 * 63);
            }
        }
        println!(
            "{{\"mode\":\"preview_{mode}\",\"cold_us\":{cold},\"p50_us\":{},\"p95_us\":{},\"samples\":{},\"lowering_hits\":{lowering},\"component_pass_hits\":{passes},\"optimization_hits\":{whole}}}",
            timings[11],
            timings[22],
            timings.len()
        );
    }
    Ok(())
}
