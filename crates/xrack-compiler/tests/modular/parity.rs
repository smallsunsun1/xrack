use std::{fs, path::Path};
use xrack_compiler::aot::{self, Options};
use xrack_runtime::{Component, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

const DIR: &str = "crates/xrack-compiler/tests/modular";
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn click<C: Component>(driver: &mut UiDriver<C>) -> Result {
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at: [30., 30.],
        })?;
    }
    Ok(())
}

#[test]
fn three_backends_route_nested_signals_and_aliased_components() -> Result {
    let path = Path::new(DIR).join("main.xr");
    let path = path.to_str().ok_or("Invalid fixture path")?;
    let mut ir =
        xrack_compiler::prepare_preview(&fs::read_to_string(path)?, path, Default::default())?;
    let catalog = ir.take_translation_catalog();
    let (vm, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&ir.module, path, catalog)?;
    let component = vm.create("Example")?;
    let size = Size::new(160., 80.);
    let mut a = UiDriver::headless(plain::Example::new(), size);
    let mut b = UiDriver::headless(modular::Example::new(), size);
    let mut c = UiDriver::headless(component.clone(), size);
    assert!(late::install_aot_values(&[]).is_err());
    late::install_aot_values(late_values::VALUES)?;
    assert!(late::install_aot_values(late_values::VALUES).is_err());
    let mut d = UiDriver::headless(late::Example::new(), size);
    let record = modular::PointRecord { n: 40 };
    for expected in [record.n, 42, 44] {
        assert_eq!(a.component().get_answer(), expected);
        assert_eq!(b.component().get_answer(), expected);
        assert_eq!(component.get("answer")?, Value::Int(expected));
        click(&mut a)?;
        click(&mut b)?;
        assert_eq!(d.component().get_answer(), expected);
        click(&mut c)?;
        click(&mut d)?;
    }
    Ok(())
}

fn generate(dir: &Path, declared: &[&str], budget: usize) -> Result<aot::Compilation> {
    let path = dir.join("main.xr");
    let units: Vec<_> = declared
        .iter()
        .map(|spec| -> Result<String> {
            let (key, src) = spec.split_once('=').ok_or("Invalid unit fixture")?;
            Ok(format!("{key}={}", dir.join(src).display()))
        })
        .collect::<Result<_>>()?;
    Ok(aot::compile(
        &fs::read_to_string(&path)?,
        path.to_str().ok_or("Invalid fixture path")?,
        None,
        None,
        &Options {
            component: "Example",
            prefix: "demo",
            units: &units,
            budget,
            pack: None,
        },
    )?)
}

#[test]
fn discovered_dependencies_and_bounded_groups_are_portable() -> Result {
    let root = Path::new(DIR);
    let found = generate(root, &[], 0)?;
    let units = found.program.plan.units();
    assert_eq!(units.len(), 3);
    let linked = |name: &str| units.iter().find(|u| u.sources.contains(name)).unwrap();
    assert!(
        linked("panel.xr")
            .dependencies
            .contains(&linked("left.xr").name)
    );
    assert!(linked("right.xr").dependencies.is_empty());
    let merged = generate(root, &[], usize::MAX)?;
    assert_eq!(merged.program.units.len(), 1);
    let files = merged.outputs(Path::new("/tmp/nested/ui.rs"))?;
    let manifest = String::from_utf8(files.manifest)?;
    assert!(!manifest.contains("/tmp/"));
    assert!(manifest.contains("demo_shared"));
    assert_eq!(files.rust.len(), 3);
    Ok(())
}

#[test]
fn reject_missing_duplicate_and_cyclic_dependencies() {
    for (declared, reason) in [
        (
            &["panel=panel.xr", "left=left.xr", "right=right.xr"][..],
            "needs dependency left",
        ),
        (&["panel:left=panel.xr", "left=left.xr"], "right.xr"),
        (
            &[
                "panel:left=panel.xr",
                "left=left.xr",
                "right=right.xr",
                "other=left.xr",
            ],
            "assigned to both",
        ),
        (
            &[
                "panel:left=panel.xr",
                "left:panel=left.xr",
                "right=right.xr",
            ],
            "cyclic",
        ),
    ] {
        let error = generate(Path::new(DIR), declared, 0)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn sibling_edit_and_unused_declaration_preserve_other_unit_bytes() -> Result {
    let dir = tempfile::tempdir()?;
    for file in ["main.xr", "left.xr", "right.xr", "panel.xr"] {
        fs::copy(Path::new(DIR).join(file), dir.path().join(file))?;
    }
    let spec = ["panel:left=panel.xr", "left=left.xr", "right=right.xr"];
    let before = generate(dir.path(), &spec, 0)?;
    let left = dir.path().join("left.xr");
    let code = fs::read_to_string(&left)?.replace("root.count + 1", "root.count + 3");
    fs::write(
        left,
        format!("component Extra inherits Rectangle {{}}\n{code}"),
    )?;
    let after = generate(dir.path(), &spec, 0)?;
    let text = |p: &aot::Compilation, key: &str| p.program.units[key].to_string();
    assert_ne!(text(&before, "left"), text(&after, "left"));
    for key in ["right", "panel"] {
        assert_eq!(text(&before, key), text(&after, key));
    }
    assert_eq!(
        before.program.root.to_string(),
        after.program.root.to_string()
    );
    Ok(())
}

#[test]
fn module_origin_survives_optimization_and_text_roundtrip() -> Result {
    let path = Path::new(DIR).join("main.xr");
    let file = path.to_str().ok_or("Invalid fixture path")?;
    let doc = xrack_compiler::parse_document(&fs::read_to_string(&path)?, file, None)?;
    let optimized = xrack_compiler::lower(&doc, file)?;
    let decoded = xrack_compiler::mlir::Module::parse(&optimized.to_mlir())?;
    decoded.verify()?;
    let mut origins: Vec<_> = decoded
        .operations()
        .filter_map(|op| op.source_module())
        .collect();
    origins.sort_unstable();
    assert_eq!(origins, ["left.xr", "panel.xr", "right.xr"]);
    Ok(())
}

#[test]
fn packed_assets_are_emitted_once_and_resolve_from_the_shared_crate() -> Result {
    let dir = tempfile::tempdir()?;
    let asset = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20" fill="#5886de"/></svg>"##;
    let source = r#"import { Glyph } from "icons.xr";
        export component Demo inherits Window { Glyph {} Glyph {} }"#;
    fs::write(dir.path().join("icon.svg"), asset)?;
    fs::write(
        dir.path().join("icons.xr"),
        r#"export component Glyph inherits Image {
        source: @image-url("icon.svg"); width: 24px; height: 24px;
    }"#,
    )?;
    let entry = dir.path().join("demo.xr");
    fs::write(&entry, source)?;
    let generated = aot::compile(
        source,
        entry.to_str().ok_or("Invalid entry path")?,
        None,
        None,
        &Options {
            component: "Demo",
            prefix: "demo",
            units: &[format!("icons={}", dir.path().join("icons.xr").display())],
            budget: 0,
            pack: Some("demo.rs.bin"),
        },
    )?;
    assert_eq!(generated.program.pack, asset.as_bytes());
    assert_eq!(
        generated
            .program
            .shared
            .to_string()
            .matches("include_bytes")
            .count(),
        1
    );
    assert!(
        !generated.program.units["icons"]
            .to_string()
            .contains("include_bytes")
    );
    assert!(!generated.program.root.to_string().contains("include_bytes"));
    Ok(())
}

#[test]
fn launcher_literal_edits_keep_all_aot_sources_stable() -> Result {
    let dir = tempfile::tempdir()?;
    for name in ["left.xr", "panel.xr", "right.xr", "main.xr"] {
        fs::copy(Path::new(DIR).join(name), dir.path().join(name))?;
    }
    let path = dir.path().join("main.xr");
    let emit = |source: &str| -> Result<_> {
        let output = aot::compile_with_values(
            source,
            path.to_str().ok_or("path")?,
            None,
            None,
            &Options {
                component: "Example",
                prefix: "iteration",
                units: &[],
                budget: 0,
                pack: None,
            },
            true,
        )?
        .outputs(Path::new("iteration.rs"))?;
        Ok(output
            .rust
            .into_iter()
            .map(|(path, ts)| (path, ts.to_string()))
            .collect::<std::collections::BTreeMap<_, _>>())
    };
    let source = fs::read_to_string(path.clone())?;
    let mut base = emit(&source)?;
    let mut after = emit(&source.replace("160px", "172px").replace("20;", "24;"))?;
    let values = Path::new("iteration.values.rs");
    assert_ne!(base.remove(values), after.remove(values));
    assert_eq!(base, after);
    let mut changed = emit(&source.replace("peer.doubled;", "peer.doubled + root.count;"))?;
    changed.remove(values);
    assert_ne!(base, changed);
    Ok(())
}
