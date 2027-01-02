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
fn all_backends_route_nested_signals_and_aliased_components() -> Result {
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
    assert!(late::install_aot_values(late_values::VALUES).is_err());
    late_mounts::install()?;
    assert!(late_mounts::install().is_err());
    assert!(late::install_aot_values(&[]).is_err());
    late::install_aot_values(late_values::VALUES)?;
    assert!(late::install_aot_values(late_values::VALUES).is_err());
    let mut d = UiDriver::headless(late::Example::new(), size);
    sharded_mounts::install()?;
    sharded::install_aot_values(sharded_values::VALUES)?;
    let mut auto = UiDriver::headless(sharded::Example::new(), size);
    let plan = b.scene().render_plan().ok_or("Missing root render plan")?;
    assert!(
        plan.declarations().start > 0,
        "imported panels precede the root"
    );
    assert_eq!(d.scene().render_plan(), Some(plan));
    assert_eq!(auto.scene().render_plan(), Some(plan));
    let record = modular::PointRecord { n: 40 };
    for expected in [record.n, 42, 44] {
        assert_eq!(a.component().get_answer(), expected);
        assert_eq!(b.component().get_answer(), expected);
        assert_eq!(component.get("answer")?, Value::Int(expected));
        // The first read must short-circuit the division by zero. After
        // each signal delivery the next read must see the current value.
        let guarded = expected != 44;
        assert_eq!(component.get("guarded")?, Value::Bool(guarded));
        assert_eq!(a.component().get_guarded(), guarded);
        assert_eq!(b.component().get_guarded(), guarded);
        assert_eq!(d.component().get_guarded(), guarded);
        assert_eq!(auto.component().get_guarded(), guarded);
        click(&mut a)?;
        click(&mut b)?;
        assert_eq!(d.component().get_answer(), expected);
        click(&mut c)?;
        click(&mut d)?;
        assert_eq!(auto.component().get_answer(), expected);
        click(&mut auto)?;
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
            panel_shards: None,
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
            panel_shards: None,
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
                panel_shards: None,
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

#[test]
fn private_panel_edits_preserve_root_and_other_implementations() -> Result {
    let dir = tempfile::tempdir()?;
    for name in ["main.xr", "left.xr", "right.xr", "panel.xr"] {
        fs::copy(Path::new(DIR).join(name), dir.path().join(name))?;
    }
    let path = dir.path().join("main.xr");
    let left = dir.path().join("left.xr");
    let input = fs::read_to_string(&path)?;
    let spec = ["panel:left=panel.xr", "left=left.xr", "right=right.xr"].map(|s| {
        let (key, name) = s.split_once('=').unwrap();
        format!("{key}={}", dir.path().join(name).display())
    });
    let options = Options {
        component: "Example",
        prefix: "example",
        units: &spec,
        budget: 0,
        panel_shards: None,
        pack: None,
    };
    let compile = |panels: &[String]| -> Result<_> {
        Ok(aot::compile_with_panels(
            &input,
            path.to_str().ok_or("Invalid path")?,
            None,
            None,
            &options,
            true,
            panels,
        )?
        .outputs(Path::new("demo.rs"))?
        .rust
        .into_iter()
        .filter(|(p, _)| !p.ends_with("demo.values.rs"))
        .map(|(p, t)| (p, t.to_string()))
        .collect::<std::collections::BTreeMap<_, _>>())
    };
    assert!(compile(&["unknown".into()]).is_err());
    assert!(compile(&["left".into(), "left".into()]).is_err());
    let panels = ["left".into(), "right".into(), "panel".into()];
    let original = fs::read_to_string(&left)?;
    let baseline = compile(&panels)?;
    for edit in [
        original.replace("root.count + 1","root.count * 2 + 1"),
        original.replace("root.changed.emit(root.count + 1);","if root.count>0 {root.changed.emit(root.count + 1);}"),
        original.replace("hit := TouchArea", "extra := Button { text: \"New\"; clicked => {root.changed.emit(5);} } hit := TouchArea"),
    ]{
        fs::write(&left,edit)?;
        let changed=compile(&panels)?;
        assert_eq!(changed.len(),baseline.len());
        for (path,rust) in &baseline{
            assert_eq!(changed[path]!=*rust,path.ends_with("demo_left.rs"),"unexpected invalidation of {path:?}");
        }
    }
    fs::write(
        &left,
        original.replace(
            "in property <int> count;",
            "in property <int> count; in property <bool> busy;",
        ),
    )?;
    let changed = compile(&panels)?;
    assert_ne!(
        changed[Path::new("demo_shared.rs")],
        baseline[Path::new("demo_shared.rs")]
    );
    Ok(())
}

fn identical(actual: &aot::Compilation, expected: &aot::Compilation) -> Result {
    let path = Path::new("compare.rs");
    let actual_files = actual.outputs(path)?;
    let expected_files = expected.outputs(path)?;
    assert_eq!(actual.program.pack, expected.program.pack);
    assert_eq!(actual_files.manifest, expected_files.manifest);
    assert_eq!(actual_files.values, expected_files.values);
    assert_eq!(actual_files.rust.len(), expected_files.rust.len());
    for ((a, tokens), (b, cold)) in actual_files.rust.into_iter().zip(expected_files.rust) {
        assert_eq!(a, b);
        assert!(
            tokens.to_string() == cold.to_string(),
            "stale Rust in {a:?}"
        );
    }
    Ok(())
}

#[test]
fn session_reuses_checked_components_and_recovers_after_invalid_edits() -> Result {
    let dir = tempfile::tempdir()?;
    let imports = ["left.xr", "right.xr", "panel.xr"].map(|name| dir.path().join(name));
    for file in &imports {
        fs::copy(Path::new(DIR).join(file.file_name().unwrap()), file)?;
    }
    let path = dir.path().join("main.xr");
    let filename = path.to_str().ok_or("Invalid fixture path")?;
    let source = fs::read_to_string(Path::new(DIR).join("main.xr"))?;
    fs::write(&path, &source)?;
    let original = fs::read_to_string(&imports[0])?;
    let options = Options {
        component: "Example",
        prefix: "demo",
        units: &[],
        budget: 0,
        panel_shards: Some(4),
        pack: None,
    };
    let mut session = aot::Session::default();
    let build = |s: &mut aot::Session| -> Result<_> {
        let current = s.compile(
            &source,
            filename,
            Some(&imports),
            Some(&[]),
            &options,
            true,
            &[],
        )?;
        let cold =
            aot::compile_with_values(&source, filename, Some(&imports), Some(&[]), &options, true)?;
        identical(&current, &cold)?;
        Ok(current)
    };
    let baseline = build(&mut session)?;
    assert_eq!(session.reuse().generated.len(), 4);
    build(&mut session)?;
    assert_eq!(session.reuse().reused.len(), 4);
    assert_eq!(session.reused_lowering().len(), 4);
    assert!(session.reused_optimization());
    assert!(session.reuse().interfaces_changed.is_empty());
    fs::write(&imports[0], original.replace("count + 1", "count + 3"))?;
    let edited = build(&mut session)?;
    assert!(!session.reused_component_passes().is_empty());
    assert_ne!(baseline.program.value_data(), edited.program.value_data());
    assert_eq!(session.reuse().generated.len(), 1);
    assert!(session.reuse().interfaces_changed.is_empty());
    assert!(session.reuse().reused.contains("Example"));
    assert_eq!(session.reused_lowering().len(), 1);
    fs::write(
        &imports[0],
        original.replace("count;", "count; in property <bool> extra;"),
    )?;
    build(&mut session)?;
    assert_eq!(session.reuse().interfaces_changed.len(), 1);
    assert!(session.reuse().generated.contains("Example"));
    assert!(
        session
            .compile(
                &source,
                filename,
                Some(&imports[1..]),
                Some(&[]),
                &options,
                true,
                &[]
            )
            .is_err()
    );
    fs::write(
        &imports[0],
        original.replace("root.count + 1", "root.unknown + 1"),
    )?;
    assert!(build(&mut session).is_err());
    fs::write(&imports[0], "component Broken inherits")?;
    assert!(build(&mut session).is_err());
    fs::write(&imports[0], original)?;
    identical(&build(&mut session)?, &baseline)?;
    Ok(())
}

#[test]
fn automatic_panels_split_a_single_source_and_guard_moved_value_slots() -> Result {
    let source = r#"
        component First inherits Rectangle { width: 11px; }
        component Second inherits Rectangle { width: 22px; }
        export component Main inherits Window { First {} Second {} target := DynamicContainer {} }
    "#;
    let mut session = aot::Session::default();
    let compile = |session: &mut aot::Session, source: &str, count| {
        session.compile(
            source,
            "inline.xr",
            Some(&[]),
            Some(&[]),
            &Options {
                component: "Main",
                prefix: "demo",
                units: &[],
                budget: 0,
                panel_shards: Some(count),
                pack: None,
            },
            true,
            &[],
        )
    };
    assert!(compile(&mut session, source, 0).is_err());
    assert!(compile(&mut session, source, 257).is_err());
    let program = compile(&mut session, source, 8)?;
    assert_eq!(program.program.plan.units().len(), 8);
    assert_eq!(
        program
            .program
            .plan
            .units()
            .iter()
            .filter(|u| !u.sources.is_empty())
            .count(),
        2
    );
    compile(&mut session, source, 1)?;
    let edit = source.replace("11px;", "11px; height: 23px;");
    let after = compile(&mut session, &edit, 1)?;
    assert!(session.reused_lowering().contains("Second"));
    assert!(!session.reused_lowering().contains("Main"));
    assert!(session.reuse().generated.contains("Second"));
    identical(&after, &compile(&mut aot::Session::single_use(), &edit, 1)?)?;
    // Exercise arena rotation and ensure earlier failure paths left no stale IR.
    for _ in 0..34 {
        identical(&compile(&mut session, &edit, 1)?, &after)?;
    }
    Ok(())
}

#[test]
fn worker_preserves_request_ids_and_republishes_every_output_after_errors() -> Result {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let driver = std::env::var("XRACK_TEST_DRIVER")?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("with spaces");
    fs::create_dir(&root)?;
    let input = root.join("main.xr");
    let source = "export component Main inherits Window { width: 100px; }";
    fs::write(&input, source)?;
    let make_args = |out: &Path| -> Vec<String> {
        let mut args = [
            "--aot-crate",
            "test_ui",
            "--rust-component",
            "Main",
            "--restrict-assets",
            "--restrict-sources",
            "--aot-values",
            "--aot-panel-shards",
            "2",
            "-o",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(out.join("generated.rs").display().to_string());
        args.push(input.display().to_string());
        args
    };
    let cold = root.join("cold");
    let warm = root.join("warm");
    fs::create_dir(&cold)?;
    let params = root.join("job.params");
    fs::write(&params, make_args(&cold).join("\n"))?;
    assert!(
        Command::new(&driver)
            .arg(format!("@{}", params.display()))
            .status()?
            .success()
    );
    let mut worker = Command::new(&driver)
        .args(["--persistent_worker", "--worker-stats"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut output = BufReader::new(worker.stdout.take().ok_or("Missing worker stdout")?);
    let mut stdin = worker.stdin.take().ok_or("Missing worker stdin")?;
    for id in 9..=16 {
        let current = match id {
            13 | 14 => "export component Main inherits Window { width: 110px; height: 50px; }",
            _ => source,
        };
        let bad_source = id == 10;
        fs::write(
            &input,
            if bad_source {
                "export component Main inherits"
            } else {
                current
            },
        )?;
        let mut args = make_args(&warm);
        if id == 11 {
            args.push("--unknown-flag".into());
        }
        if warm.exists() {
            fs::remove_dir_all(&warm)?;
        }
        fs::create_dir(&warm)?;
        if id == 13 {
            // Fail after compilation, while publishing the changed generation.
            fs::create_dir(warm.join("generated.rs.values.json"))?;
        }
        writeln!(stdin, "{}", json!({"requestId":id,"arguments":args}))?;
        stdin.flush()?;
        let mut line = String::new();
        assert!(output.read_line(&mut line)? > 0);
        let response: Value = serde_json::from_str(&line)?;
        assert_eq!(response["requestId"], id);
        if bad_source || id == 11 {
            assert_eq!(response["exitCode"], 1);
            assert!(
                response["output"]
                    .as_str()
                    .unwrap()
                    .contains(if bad_source {
                        "main.xr"
                    } else {
                        "--unknown-flag"
                    })
            );
            continue;
        }
        if id == 13 {
            assert_eq!(response["exitCode"], 1);
            continue;
        }
        assert_eq!(response["exitCode"], 0, "{response}");
        let stats: Value = serde_json::from_str(
            response["output"]
                .as_str()
                .unwrap()
                .trim()
                .strip_prefix("XRACK_AOT ")
                .unwrap(),
        )?;
        assert_eq!(stats["codegen_hits"], u32::from(matches!(id, 12 | 14 | 16)));
        assert_eq!(stats["formatting_hits"], u32::from(matches!(id, 12 | 16)));
        if id == 14 || id == 15 {
            assert!(
                Command::new(&driver)
                    .arg(format!("@{}", params.display()))
                    .status()?
                    .success()
            );
        }
        for entry in fs::read_dir(&cold)? {
            let entry = entry?;
            assert_eq!(
                fs::read(entry.path())?,
                fs::read(warm.join(entry.file_name()))?
            );
        }
    }
    drop(stdin);
    assert!(worker.wait()?.success());
    Ok(())
}

#[test]
fn cached_raw_ir_rechecks_text_resources_and_the_asset_allowlist() -> Result {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("resource.xr");
    let file = entry.to_str().ok_or("Invalid fixture path")?;
    let asset = dir.path().join("caption.txt");
    let source = r#"
        component FileCaption inherits Text { text: @text-file("caption.txt"); }
        export component Main inherits Window { FileCaption {} }
    "#;
    fs::write(&entry, source)?;
    let options = Options {
        component: "Main",
        prefix: "demo",
        units: &[],
        budget: 0,
        panel_shards: Some(2),
        pack: Some("resource.bin"),
    };
    let compile = |session: &mut aot::Session, assets: &[std::path::PathBuf]| {
        session.compile(source, file, Some(&[]), Some(assets), &options, true, &[])
    };
    let mut session = aot::Session::default();
    let declared = std::slice::from_ref(&asset);
    fs::write(&asset, "first")?;
    let before = compile(&mut session, declared)?;
    assert!(compile(&mut session, &[]).is_err());
    fs::write(&asset, "other")?;
    let after = compile(&mut session, declared)?;
    assert_eq!(
        session
            .reused_component_passes()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["Main"]
    );
    assert_eq!(session.reused_lowering().len(), 2);
    assert!(!session.reused_optimization());
    let caption = |p: &aot::Compilation| {
        p.program
            .units
            .values()
            .map(ToString::to_string)
            .collect::<String>()
    };
    assert!(caption(&before).contains("\"first\""));
    assert!(caption(&after).contains("\"other\""));
    identical(&after, &compile(&mut aot::Session::single_use(), declared)?)?;
    Ok(())
}

#[test]
fn root_scalar_binding_edits_only_change_launcher_code_and_literal_data() -> Result {
    let path = Path::new(DIR).join("main.xr");
    let source = fs::read_to_string(&path)?;
    let file = path.to_str().ok_or("Invalid fixture path")?;
    let options = Options {
        component: "Example",
        prefix: "demo",
        units: &[],
        budget: 0,
        panel_shards: Some(4),
        pack: None,
    };
    let mut session = aot::Session::default();
    let mut compile = |text: &str| -> Result<_> {
        let output = session.compile(text, file, None, None, &options, true, &[])?;
        identical(
            &output,
            &aot::compile_with_values(text, file, None, None, &options, true)?,
        )?;
        Ok(output.program)
    };
    let baseline = compile(&source)?;
    let edit = source.replace("root.count > 50 ?", "root.count > 50 && root.count != 60 ?");
    let changed = compile(&edit)?;
    assert!(baseline.root.to_string() == changed.root.to_string());
    assert!(baseline.shared.to_string() == changed.shared.to_string());
    for (key, original) in &baseline.units {
        assert!(original.to_string() == changed.units[key].to_string());
    }
    assert_ne!(
        baseline.mounts.as_ref().unwrap().to_string(),
        changed.mounts.as_ref().unwrap().to_string()
    );
    assert_ne!(baseline.value_data(), changed.value_data());
    assert_eq!(
        changed.mounts.as_ref().unwrap().to_string(),
        compile(&edit)?.mounts.as_ref().unwrap().to_string()
    );
    Ok(())
}

#[test]
fn retargeting_an_alias_invalidates_its_callers_but_preserves_peers() -> Result {
    let source = r#"
        component Child inherits Rectangle {
            in-out property <int> first: 10;
            in-out property <int> other: 20;
            in-out property <int> selected <-> root.first;
        }
        component Peer inherits Rectangle { width: 20px; }
        export component Main inherits Window {
            nested := Child {}
            Peer {}
            out property <int> answer <- nested.selected;
        }
    "#;
    let mut session = aot::Session::default();
    let build = |s: &mut aot::Session, text: &str| {
        s.compile(
            text,
            "alias.xr",
            Some(&[]),
            Some(&[]),
            &Options {
                component: "Main",
                prefix: "aliases",
                units: &[],
                budget: 0,
                panel_shards: Some(4),
                pack: None,
            },
            true,
            &[],
        )
    };
    build(&mut session, source)?;
    let changed = source.replace("root.first", "root.other");
    let result = build(&mut session, &changed)?;
    assert!(session.reuse().interfaces_changed.contains("Child"));
    assert!(session.reuse().generated.contains("Main"));
    assert!(session.reuse().reused.contains("Peer"));
    identical(&result, &build(&mut aot::Session::single_use(), &changed)?)?;
    Ok(())
}

#[test]
fn frontend_rechecks_search_roots_declared_sources_and_virtual_directories() -> Result {
    use std::collections::BTreeMap;
    use xrack_compiler::{
        PreviewCompiler,
        ir::{FrontendSession, SourceContext, modules::normalize_source_path},
    };
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let path = root.join("app.xr");
    let filename = path.to_str().unwrap();
    let entry = r#"import { Tile } from "xrack/ui/tile.xr";
        export component Main inherits Window { Tile {} }"#;
    let tile = "export component Tile inherits Rectangle { width: 10px; }";
    let sdk = root.join("installed");
    fs::create_dir(&sdk)?;
    let installed = sdk.join("tile.xr");
    fs::write(&installed, tile)?;

    let mut preview = PreviewCompiler::default();
    let installed_ui =
        preview.prepare_with_ui_modules(entry, filename, Default::default(), Some(&sdk))?;
    assert!(installed_ui.inputs.contains(&installed));
    let overlay = root.join("xrack/ui/tile.xr");
    let edited = BTreeMap::from([(overlay.clone(), tile.replace("10px", "73px"))]);
    let local_ui = preview.prepare_with_ui_modules(entry, filename, edited, Some(&sdk))?;
    assert!(local_ui.inputs.contains(&overlay));
    assert!(!local_ui.inputs.contains(&installed));
    assert_ne!(local_ui.module.to_mlir(), installed_ui.module.to_mlir());
    assert!(!overlay.parent().unwrap().exists());
    let back = preview.prepare_with_ui_modules(entry, filename, Default::default(), Some(&sdk))?;
    assert_eq!(back.module.to_mlir(), installed_ui.module.to_mlir());

    fs::create_dir_all(overlay.parent().unwrap())?;
    fs::write(&overlay, tile)?;
    let mut frontend = FrontendSession::default();
    let allowed = std::slice::from_ref(&overlay);
    let doc = frontend
        .resolve(entry, &path, SourceContext::Modular(Some(allowed)))
        .unwrap();
    frontend.analyze(&doc).unwrap();
    let same = frontend
        .resolve(entry, &path, SourceContext::Modular(Some(allowed)))
        .unwrap();
    frontend.analyze(&same).unwrap();
    assert_eq!(frontend.reused_sources(), 2);
    assert_eq!(frontend.reused_components().len(), 2);
    let denied = frontend.resolve(entry, &path, SourceContext::Modular(Some(&[])));
    assert!(denied.is_err());
    assert!(frontend.reused_components().is_empty());
    assert!(
        frontend
            .take_dependencies()
            .inputs
            .contains_key(&normalize_source_path(&overlay))
    );
    // A standalone URI may not consume an earlier local graph.
    let standalone = SourceContext::Standalone {
        import_error: "no imports",
    };
    assert!(frontend.resolve(entry, &path, standalone).is_err());
    assert!(frontend.take_dependencies().inputs.is_empty());
    let repaired = frontend
        .resolve(entry, &path, SourceContext::Modular(Some(allowed)))
        .unwrap();
    assert_eq!(repaired, doc);
    Ok(())
}

#[test]
fn lowering_reuses_only_the_body_that_produced_the_previous_operation() {
    use xrack_compiler::{
        ir::FrontendSession,
        mlir::{self, LoweringCache},
        parse,
    };
    let source = r#"component Left inherits Rectangle { width: 20px; }
        component Right inherits Rectangle { width: 30px; }
        export component App inherits Window { Left {} Right {} }"#;
    let first = parse(source).unwrap();
    let changed = parse(&source.replace("20px", "51px")).unwrap();
    let invalid = parse(&source.replace("20px", "true")).unwrap();
    let mut front = FrontendSession::default();
    let mut cache = LoweringCache::default();
    let check = front.analyze(&first).unwrap();
    let old = cache.lower(&check, "ui.xr").unwrap();
    // An editor request checked the change without lowering it.
    let skipped = front.analyze(&changed).unwrap();
    assert!(!check.components()[0].same_analysis(&skipped.components()[0]));
    assert!(check.components()[1].same_analysis(&skipped.components()[1]));
    assert!(front.analyze(&invalid).is_err());
    assert!(front.reused_components().is_empty());
    let current = front.analyze(&changed).unwrap();
    assert_eq!(front.reused_components().len(), 3);
    let lowered = cache.lower(&current, "ui.xr").unwrap();
    assert_eq!(
        cache
            .reused()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["Right"]
    );
    assert_ne!(old.to_mlir(), lowered.to_mlir());
    assert_eq!(
        lowered.to_mlir(),
        mlir::lower_module(&changed, "ui.xr").unwrap().to_mlir()
    );
    // Changing the entry file or handing the backend a different session
    // invalidates the raw operations, including their source locations.
    let independent = FrontendSession::default().analyze(&changed).unwrap();
    cache.lower(&independent, "ui.xr").unwrap();
    assert!(cache.reused().is_empty());
    let other = cache.lower(&independent, "other.xr").unwrap();
    assert!(cache.reused().is_empty());
    for generation in 1..=34 {
        let result = cache.lower(&independent, "other.xr").unwrap();
        assert_eq!(result.to_mlir(), other.to_mlir());
        assert_eq!(cache.reused().len(), if generation == 32 { 0 } else { 3 });
    }
}

#[test]
fn preview_rechecks_text_before_reusing_optimized_ir_after_errors() -> Result {
    use std::collections::BTreeMap;
    use xrack_compiler::{PreviewCompiler, prepare_preview};

    let dir = tempfile::tempdir()?;
    let name = dir.path().join("app.xr");
    let file = name.to_str().ok_or("Invalid fixture path")?;
    let caption = dir.path().join("chapter.txt");
    let source = r#"export component Caption inherits Window {
        out property <string> title-text <- @text-file("chapter.txt");
    }"#;
    fs::write(&caption, "before")?;
    let mut compiler = PreviewCompiler::default();
    let first = compiler.prepare(source, file, BTreeMap::new())?;
    assert!(!compiler.reused_optimization());
    let mut watcher = std::thread::spawn({
        let name = file.to_owned();
        move || {
            let next = compiler.prepare(source, &name, BTreeMap::new()).unwrap();
            assert!(compiler.reused_optimization());
            // No raw MLIR handles moved into this watcher thread.
            assert!(compiler.reused_lowering().is_empty());
            assert_eq!(compiler.frontend().reused_components().len(), 1);
            (compiler, next.module.to_mlir())
        }
    })
    .join()
    .unwrap();
    assert_eq!(first.module.to_mlir(), watcher.1);
    let compiler = &mut watcher.0;
    assert!(
        compiler
            .prepare("export component {", file, Default::default())
            .is_err()
    );
    assert!(!compiler.reused_optimization());
    assert!(compiler.frontend().reused_components().is_empty());
    let buffer = BTreeMap::from([(caption.clone(), "new chapter".to_owned())]);
    let overlay = compiler.prepare(source, file, buffer.clone())?;
    assert!(!compiler.reused_optimization());
    assert_ne!(overlay.module.to_mlir(), first.module.to_mlir());
    assert_eq!(
        overlay.module.to_mlir(),
        prepare_preview(source, file, buffer)?.module.to_mlir()
    );
    fs::remove_file(caption)?;
    assert!(compiler.prepare(source, file, Default::default()).is_err());
    assert!(!compiler.reused_optimization());
    Ok(())
}

#[test]
fn preview_reuses_local_passes_but_replans_the_complete_module() -> Result {
    use xrack_compiler::{PreviewCompiler, prepare_preview};
    let mut compiler = PreviewCompiler::default();
    let filename = "panel-caches.xr";
    let first = r#"component Badge inherits Rectangle { width: 10px; }
component Title inherits Text { text: "stable"; }
export component Screen inherits Window { Badge {} Title {} }"#;
    let second = first.replace("10px", "18px");
    let run = |compiler: &mut PreviewCompiler, source: &str| -> Result {
        let output = compiler.prepare(source, filename, Default::default())?;
        let cold = prepare_preview(source, filename, Default::default())?;
        assert_eq!(output.module.to_mlir(), cold.module.to_mlir());
        assert_eq!(output.inputs, cold.inputs);
        Ok(())
    };
    run(&mut compiler, first)?;
    assert!(compiler.reused_component_passes().is_empty());
    run(&mut compiler, &second)?;
    assert!(compiler.reused_lowering().contains("Title"));
    assert!(compiler.reused_component_passes().contains("Title"));
    assert!(!compiler.reused_component_passes().contains("Badge"));
    run(&mut compiler, &second)?;
    assert!(compiler.reused_optimization());
    assert!(compiler.reused_component_passes().is_empty());
    assert!(
        compiler
            .prepare("export component {", filename, Default::default())
            .is_err()
    );
    assert!(compiler.reused_lowering().is_empty());
    assert!(compiler.reused_component_passes().is_empty());
    // Remove, add and reorder bodies. Follow this with enough edits to
    // force the MLIR context rotation even if every partial hit succeeds.
    let (badge, other) = first.split_once('\n').unwrap();
    let (title, screen) = other.split_once('\n').unwrap();
    run(&mut compiler, &format!("{title}\n{badge}\n{screen}"))?;
    run(
        &mut compiler,
        &format!("{badge}\n{}", screen.replace(" Title {}", "")),
    )?;
    for tick in 0..35 {
        run(
            &mut compiler,
            &first.replace("10px", &format!("{}px", tick + 20)),
        )?;
    }
    Ok(())
}

#[test]
fn changed_records_prevent_reusing_schema_dependent_passes() -> Result {
    use xrack_compiler::{PreviewCompiler, prepare_preview};
    let mut compiler = PreviewCompiler::default();
    let file = "record-schema.xr";
    let source = r#"export struct Datum { value: int }
component SchemaCaption inherits Text { text: "text"; }
export component Screen inherits Window { in property <Datum> datum; SchemaCaption {} }"#;
    compiler.prepare(source, file, Default::default())?;
    let changed = source.replace("value: int", "value: string");
    let actual = compiler.prepare(&changed, file, Default::default())?;
    let cold = prepare_preview(&changed, file, Default::default())?;
    assert_eq!(actual.module.to_mlir(), cold.module.to_mlir());
    assert!(compiler.reused_component_passes().is_empty());
    Ok(())
}
