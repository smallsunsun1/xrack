//! Run a native archive through the same getters as file-backed execution.
use std::{fs, io::Write, path::Path};
use xrack_assets::native::{Pack, Writer};
use xrack_runtime::{Image, Value, scene3d::MeshAsset};
use xrack_scene_import::MeshSource;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[test]
fn aot_loads_standalone_models_and_images_like_the_interpreter() -> Result {
    let file = "tests/scene3d/native_art.xr";
    let ir = xrack_compiler::prepare_preview(&fs::read_to_string(file)?, file, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&ir.module, file, None)?;
    let live = program.create("NativeArt")?;
    let mut aot = native_art_ui::NativeArt::new();
    let pack = native_art_ui::xrack_assets()?;
    pack.verify()?;
    for active in [false, true, false] {
        aot.set_alternate(active);
        live.set("alternate", Value::Bool(active))?;
        let image = aot.get_card();
        assert!(
            live.get("card")?
                .eq_with_image_assets(&Value::Image(image.clone()))
        );
        assert_eq!(matches!(image, Image::Animated(_)), active);
        let key = aot.get_panel();
        assert_eq!(live.get("panel")?, Value::String(key.clone()));
        let asset = pack.mesh(&key).ok_or("missing cooked mesh")?;
        let MeshAsset::Animated(rig) = &asset else {
            return Err("lost animation bindings".into());
        };
        assert_eq!(rig.clips().len(), if active { 2 } else { 1 });
        assert_eq!(rig.skins().len(), 1);
        assert_eq!(
            rig.meshes().iter().any(|m| m.morph_geometry().is_some()),
            active
        );
        assert_eq!(
            pack.mesh(&key),
            Some(asset),
            "repeated loads share the same rig"
        );
    }
    assert!(pack.mesh(&aot.get_animated()).is_some());
    assert!(pack.texture(&aot.get_source()).is_some());
    Ok(())
}

#[test]
fn grouped_gltf_and_independent_texture_share_one_registered_view() -> Result {
    let entry = "tests/scene3d/native_grouped.xr";
    let ir =
        xrack_compiler::prepare_preview(&fs::read_to_string(entry)?, entry, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&ir.module, entry, None)?;
    let live = program.create("GroupedArt")?;
    assert!(native_grouped::xrack_assets().is_err());
    native_grouped_mounts::install()?;
    let pack = native_grouped::xrack_assets()?;
    pack.verify()?;
    let mut view = native_grouped::GroupedArt::new();
    assert_eq!(live.get("sign")?, Value::String(view.get_sign()));
    assert_eq!(live.get("pattern")?, Value::String(view.get_pattern()));
    assert!(pack.mesh(&view.get_sign()).is_some());
    assert!(pack.texture(&view.get_pattern()).is_some());
    assert_eq!(view.get_visits(), 10);
    view.invoke_visit();
    assert_eq!(view.get_visits(), 20);
    Ok(())
}

#[test]
fn changing_geometry_and_image_content_leaves_rust_unchanged() -> Result {
    let temp = tempfile::tempdir()?;
    let mesh = temp.path().join("sample.gltf");
    let png = temp.path().join("icon.png");
    let output = temp.path().join("view.xra");
    let main = temp.path().join("main.xr");
    let filename = main.to_str().ok_or("invalid test name")?;
    let source = r#"export component Root inherits Window {
        out property <string> model-id <- @mesh-url("sample.gltf");
        out property <image> icon <- @image-url("icon.png");
    }"#;
    fs::write(&main, source)?;
    let doc = xrack_compiler::parse_document(source, filename, None)?;
    let resolve = || -> Result<(String, Vec<u8>)> {
        let (tokens, plan) = xrack_compiler::generate_native_document(
            &doc, filename, None, &output, None, false, false,
        )?;
        assert!(plan.is_none());
        Ok((tokens.to_string(), fs::read(&output)?))
    };
    fs::copy("tests/scene3d/scene3d_pbr.gltf", &mesh)?;
    fs::copy("examples/media/assets/sprite-atlas.png", &png)?;
    let (first, original) = resolve()?;
    assert!(!first.contains("include_bytes") && !first.contains("MeshMaterial"));
    fs::copy("examples/puzzle3d/models/texture-catalog-stripes.png", &png)?;
    let (second, updated) = resolve()?;
    assert_eq!(first, second);
    assert_ne!(original, updated);
    fs::copy("examples/puzzle3d/models/glass.gltf", &mesh)?;
    let (third, final_data) = resolve()?;
    assert_eq!(second, third);
    assert_ne!(updated, final_data);
    Ok(())
}

#[test]
fn cargo_reports_all_external_inputs_without_linking_their_data() -> Result {
    use xrack_compiler::{CargoOutput, compile_cargo, widgets::use_facade_runtime};
    let root = tempfile::tempdir()?;
    let path = root.path().join("xrack_ui.xra");
    let entry = "tests/scene3d/native_art.xr";
    let (tokens, inputs, _) = compile_cargo(
        &fs::read_to_string(entry)?,
        entry,
        None,
        None,
        CargoOutput::External(&path),
        &["NativeArt".to_owned()],
    )?;
    let generated = use_facade_runtime(tokens).to_string();
    assert!(generated.contains("__xrack_runtime"));
    assert!(generated.contains("__xrack_assets"));
    assert!(generated.contains("xrack_ui.xra"));
    assert!(!generated.contains("include_bytes"));
    assert!(!generated.contains("MeshPbr"));
    assert!(path.metadata()?.len() > 0);
    for file in [
        "native_art.xr",
        "native_art_panel.xr",
        "pulse.gif",
        "sprite-atlas.png",
        "morph-panel.glb",
        "skinned-panel.glb",
        "animated-panel.glb",
        "texture-catalog-stripes.png",
    ] {
        assert!(
            inputs.iter().any(|p| p.ends_with(file)),
            "missing Cargo input {file}"
        );
    }
    Ok(())
}

#[test]
fn cooked_materials_instances_variants_and_texture_catalogs_roundtrip() -> Result {
    let root = tempfile::tempdir()?;
    let path = root.path().join("data.xra");
    let mut writer = Writer::create(&path, xrack_resources::pack_mesh_image)?;
    let names = [
        "glass.gltf",
        "material-variants.gltf",
        "gpu-instances.gltf",
        "texture-catalog-panel.gltf",
        "skinned-panel.glb",
        "morph-panel.glb",
    ];
    for name in names {
        let src = Path::new("examples/puzzle3d/models").join(name);
        let (mesh, _) = MeshSource::Gltf.load(&src, None)?;
        writer.mesh(name, &mesh)?;
    }
    let interface = writer.finish()?;
    let pack = Pack::open(&path, interface)?;
    let other = root.path().join("again.xra");
    let mut again = Writer::create(&other, xrack_resources::pack_mesh_image)?;
    for name in names {
        let mesh = pack.mesh(name).ok_or("missing mesh")?;
        assert!(!mesh.geometry_meshes().is_empty());
        again.mesh(name, &mesh)?;
    }
    assert_eq!(again.finish()?, interface);
    assert_eq!(fs::read(path)?, fs::read(other)?);
    Ok(())
}

#[test]
fn verify_fails_on_bad_index_ranges_wrong_schema_or_damaged_payload() -> Result {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("data.xra");
    let mut writer = Writer::create(&file, xrack_resources::pack_mesh_image)?;
    writer.fonts(&[vec![0, 1, 2, 3]])?;
    let hash = writer.finish()?;
    Pack::open(&file, hash)?.verify()?;
    assert!(Pack::open(&file, hash ^ 1).is_err());
    let mut data = fs::read(&file)?;
    data[9] ^= 1;
    fs::write(&file, &data)?;
    assert!(Pack::open(&file, hash)?.verify().is_err());
    data[9] ^= 1;
    let end = data.len() - 24;
    data[end..end + 8].fill(255);
    fs::write(&file, &data)?;
    assert!(Pack::open(&file, hash).is_err());
    let mut truncated = fs::File::create(&file)?;
    truncated.write_all(&data[..7])?;
    drop(truncated);
    assert!(Pack::open(&file, hash).is_err());
    Ok(())
}

#[test]
fn imported_globals_share_one_lazy_registry_per_root_across_crate_boundaries() -> Result {
    let file = "tests/scene3d/native_art.xr";
    let ir = xrack_compiler::prepare_preview(&fs::read_to_string(file)?, file, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&ir.module, file, None)?;
    let live = program.create("NativeArt")?;
    let mut plain = native_art_ui::NativeArt::new();
    let mut linked = native_units::NativeArt::new();
    let other = native_units::NativeArt::new();
    native_units::xrack_assets()?.verify()?;
    native_panels::xrack_assets()?.verify()?;
    native_panels_mounts::install()?;
    native_panels::install_aot_values(native_panels_values::VALUES)?;
    let mut automatic = native_panels::NativeArt::new();
    let mut manual_card = native_units::NativeArt::new();
    let mut auto_card = native_panels::NativeArt::new();
    for expected in [11, 22, 33] {
        assert_eq!(live.get("visits")?, Value::Int(expected));
        assert_eq!(plain.get_visits(), expected);
        assert_eq!(linked.get_visits(), expected);
        assert_eq!(automatic.get_visits(), expected);
        assert_eq!(other.get_visits(), 11);
        live.invoke("visit", &[])?;
        plain.invoke_visit();
        linked.invoke_visit();
        automatic.invoke_visit();
    }
    for active in [false, true, false] {
        manual_card.set_alternate(active);
        auto_card.set_alternate(active);
        assert_eq!(manual_card.get_card(), auto_card.get_card());
        let key = manual_card.get_panel();
        assert_eq!(key, auto_card.get_panel());
        assert!(native_units::xrack_assets()?.mesh(&key).is_some());
        assert!(native_panels::xrack_assets()?.mesh(&key).is_some());
    }
    Ok(())
}

mod inventory {
    use super::*;
    use std::{io, path::PathBuf};
    use xrack_assets::native::stage_player_assets;

    fn sample(dir: &Path) -> io::Result<PathBuf> {
        let host = dir.join("original.exe");
        fs::write(&host, b"host")?;
        fs::write(
            dir.join("original.xrassets"),
            br#"{"version":1,"files":["art.xra"]}"#,
        )?;
        let mut data = Writer::create(&dir.join("art.xra"), |_| Err("unused".into()))?;
        data.fonts(&[vec![1, 2, 3]])?;
        data.finish()?;
        Ok(host)
    }
    #[test]
    fn export_and_reexport_preserve_only_declared_assets() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let from = sample(root.path())?;
        fs::write(root.path().join("unrelated.xra"), b"unrelated")?;
        let out = root.path().join("first");
        let second = root.path().join("second");
        fs::create_dir(&out)?;
        fs::create_dir(&second)?;
        let player = out.join("repacked.exe");
        assert_eq!(stage_player_assets(&from, &player)?, 1);
        assert_eq!(stage_player_assets(&player, &second.join("final.exe"))?, 1);
        assert_eq!(
            fs::read(root.path().join("art.xra"))?,
            fs::read(second.join("content/art.xra"))?
        );
        assert!(!out.join("content/unrelated.xra").exists());
        assert!(stage_player_assets(&from, &player).is_err());
        Ok(())
    }
    #[test]
    fn reject_damaged_undeclared_and_duplicate_files() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let from = sample(root.path())?;
        let out = root.path().join("out");
        fs::create_dir(&out)?;
        let player = out.join("player");
        let marker = root.path().join("original.xrassets");
        let saved = fs::read(&marker)?;
        for files in [
            r#"["../art.xra"]"#,
            r#"["art.xra","Art.xra"]"#,
            r#"["art.exe"]"#,
            r#"["foo\\bar.xra"]"#,
        ] {
            fs::write(&marker, format!(r#"{{"version":1,"files":{files}}}"#))?;
            assert!(stage_player_assets(&from, &player).is_err());
        }
        fs::write(&marker, saved)?;
        fs::OpenOptions::new()
            .append(true)
            .open(root.path().join("art.xra"))?
            .write_all(b"corruption")?;
        assert!(stage_player_assets(&from, &player).is_err());
        assert!(!out.join("player.xrassets").exists());
        Ok(())
    }
}

#[test]
fn panel_resource_names_are_data_and_shape_changes_stay_local() -> Result {
    use xrack_compiler::{
        NativeOutput,
        aot::{Options, Session},
    };
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("main.xr");
    let child = dir.path().join("icons.xr");
    let archive = dir.path().join("view.xra");
    let source = r#"import { Glyph } from "icons.xr";
        export component Demo inherits Window { Glyph {} }"#;
    fs::write(&entry, source)?;
    for name in ["first.png", "next.png"] {
        fs::copy(
            "examples/media/assets/sprite-atlas.png",
            dir.path().join(name),
        )?;
    }
    let options = Options {
        component: "Demo",
        prefix: "view",
        units: &[format!("icons={}", child.display())],
        budget: 0,
        panel_shards: None,
        pack: None,
    };
    let mut compiler = Session::default();
    let mut generate = |name: &str, size: &str| -> Result<(String, String, String, String)> {
        fs::write(
            &child,
            format!(
                r#"export component Glyph inherits Image {{
                source: @image-url("{name}"); width: 24px; {size}
            }}"#
            ),
        )?;
        let generated = compiler.compile_to(
            source,
            entry.to_str().ok_or("invalid test path")?,
            None,
            None,
            &options,
            true,
            &["icons".into()],
            Some(NativeOutput {
                file: &archive,
                runfile: None,
                split: false,
                shards: false,
                files: &[],
                runtime_values: true,
            }),
        )?;
        let output = generated.outputs(&entry.with_extension("rs"))?;
        let manifest = String::from_utf8(output.manifest)?;
        assert!(manifest.contains("view_mounts"));
        let view = generated.program;
        Ok((
            view.shared.to_string(),
            view.root.to_string(),
            view.units["icons"].to_string(),
            view.mounts.ok_or("missing installation")?.to_string(),
        ))
    };
    let first = generate("first.png", "")?;
    let renamed = generate("next.png", "")?;
    let resized = generate("next.png", "height: 47px;")?;
    assert!(first.2 == renamed.2, "image rename rebuilt the panel");
    assert!(!first.2.contains("first.png"));
    assert!(renamed.2 != resized.2, "new height was not emitted");
    for (a, b) in [(&first, &renamed), (&renamed, &resized)] {
        assert!(a.0 == b.0, "shared source changed");
        assert!(a.1 == b.1, "root source changed");
        assert!(
            a.3 != b.3,
            "launcher is missing the new interface or bank size"
        );
    }
    Ok(())
}

#[test]
fn retargeting_assets_keeps_slot_order_and_refreshes_the_external_values() -> Result {
    use xrack_compiler::{
        NativeOutput,
        aot::{Options, Session},
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let entry = root.join("main.xr");
    let file = entry.to_str().ok_or("invalid fixture path")?;
    let archive = root.join("assets.xra");
    for id in ["a", "b"] {
        fs::copy(
            "examples/puzzle3d/models/texture-catalog-stripes.png",
            root.join(format!("{id}.png")),
        )?;
        fs::copy(
            "examples/puzzle3d/models/morph-panel.glb",
            root.join(format!("{id}.glb")),
        )?;
    }
    let opts = Options {
        component: "View",
        prefix: "view",
        units: &[],
        budget: 5000,
        panel_shards: None,
        pack: None,
    };
    // Keep both names in the inventory. Changing the third selection can
    // then reuse both the compiled interface and the same number of slots.
    let generate = |session: &mut Session,
                    id: &str,
                    caption: &str,
                    runtime_values: bool|
     -> Result<(String, String, Vec<String>)> {
        let source = format!(
            r#"export component View inherits Window {{
                out property <string> primary <- @texture-url("a.png");
                out property <string> secondary <- @texture-url("b.png");
                out property <string> selected <- @texture-url("{id}.png");
                out property <string> first <- @mesh-url("a.glb");
                out property <string> next <- @mesh-url("b.glb");
                out property <string> chosen <- @mesh-url("{id}.glb");
                out property <image> card <- @image-url("{id}.png");
                out property <image> left-icon <- @image-url("a.png");
                out property <image> right-icon <- @image-url("b.png");
                out property <string> phrase <- @text-file("caption.txt");
            }}"#
        );
        fs::write(&entry, &source)?;
        fs::write(root.join("caption.txt"), caption)?;
        let compiled = session.compile_to(
            &source,
            file,
            None,
            None,
            &opts,
            true,
            &[],
            Some(NativeOutput {
                file: &archive,
                runfile: None,
                split: false,
                shards: false,
                files: &[],
                runtime_values,
            }),
        )?;
        let logic = compiled.program.root.to_string();
        let shared = compiled.program.shared.to_string();
        let slots = compiled
            .program
            .value_data()
            .into_iter()
            .flat_map(|(_, text)| text)
            .collect();
        Ok((logic, shared, slots))
    };
    let mut session = Session::default();
    let a = generate(&mut session, "a", "first draft", true)?;
    let original = fs::read(archive.with_extension("values.xra"))?;
    let b = generate(&mut session, "b", "next draft", true)?;
    assert!(a.0 == b.0 && a.1 == b.1);
    assert!(!a.0.contains("a.png") && !a.0.contains("a.glb") && !a.0.contains("first draft"));
    assert!(a.2.contains(&"first draft".to_owned()));
    assert!(b.2.contains(&"next draft".to_owned()));
    assert_eq!(a.2.len(), b.2.len());
    assert_eq!(a.2.iter().zip(&b.2).filter(|(l, r)| l != r).count(), 4);
    assert_ne!(original, fs::read(archive.with_extension("values.xra"))?);
    // The same compiler process may serve a target with compiled-in keys.
    let embedded = generate(&mut session, "b", "next draft", false)?;
    assert!(embedded.0.contains("b.glb") && embedded.0.contains("next draft"));
    let restored = generate(&mut session, "a", "first draft", true)?;
    assert!(a == restored);
    assert_eq!(original, fs::read(archive.with_extension("values.xra"))?);
    Ok(())
}

#[test]
fn data_only_literals_drive_callbacks_in_linked_and_registered_views() -> Result {
    let early = runtime_panels::xrack_assets()
        .err()
        .expect("registration is required");
    assert!(early.to_string().contains("Install the AOT panels"));
    runtime_panels_mounts::install()?;
    assert!(runtime_panels_mounts::install().is_err());
    runtime_units::xrack_assets()?.verify()?;
    runtime_panels::xrack_assets()?.verify()?;
    let mut joined = runtime_units::NativeArt::new();
    let mut split = runtime_panels::NativeArt::new();
    let mut control = native_art_ui::NativeArt::new();
    for enabled in [false, true, false] {
        joined.set_alternate(enabled);
        split.set_alternate(enabled);
        control.set_alternate(enabled);
        assert_eq!(joined.get_visits(), control.get_visits());
        assert_eq!(split.get_visits(), control.get_visits());
        assert_eq!(joined.get_card(), control.get_card());
        assert_eq!(split.get_card(), control.get_card());
        assert_eq!(joined.get_panel(), control.get_panel());
        assert_eq!(split.get_panel(), control.get_panel());
        assert_eq!(joined.get_source(), control.get_source());
        assert_eq!(split.get_source(), control.get_source());
        joined.invoke_visit();
        split.invoke_visit();
        control.invoke_visit();
    }
    Ok(())
}

#[test]
fn value_banks_require_matching_layout_and_keep_exact_bits() -> Result {
    let root = tempfile::tempdir()?;
    let path = root.path().join("ui.xra");
    let file = root.path().join("ui.values.xra");
    let mut main = Writer::create(&path, xrack_resources::pack_mesh_image)?;
    main.values_file("ui.values.xra")?;
    let interface = main.finish()?;
    assert!(Pack::open(&path, interface).is_err());
    let data = vec![
        (
            vec![u64::MAX, (-0.0f64).to_bits()],
            vec!["Étage".to_owned()],
        ),
        (vec![], vec![]),
    ];
    let mut output = Writer::create(&file, xrack_resources::pack_mesh_image)?;
    output.values(&data)?;
    output.finish()?;
    let pack = Pack::open(&path, interface)?;
    assert!(pack.values(&[(2, 0), (0, 1)]).is_err());
    assert!(pack.values(&[(2, 1)]).is_err());
    let shape = [(2, 1), (0, 0)];
    assert_eq!(pack.values(&shape)?, &data);
    drop(pack);
    let mut invalid = fs::read(&file)?;
    invalid[15] ^= 1;
    fs::write(file, invalid)?;
    assert!(Pack::open(&path, interface)?.values(&shape).is_err());
    Ok(())
}

#[test]
fn changing_a_tuning_value_changes_only_the_external_table() -> Result {
    use xrack_compiler::{
        NativeOutput,
        aot::{Options, Session},
    };
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("view.xra");
    let source = temp.path().join("test.xr");
    let file = source.to_str().ok_or("invalid test directory")?;
    let opts = Options {
        component: "View",
        prefix: "view",
        units: &[],
        budget: 5000,
        panel_shards: None,
        pack: None,
    };
    let mut compiler = Session::default();
    let mut cook = |threshold: &str| -> Result<(String, String, Vec<u8>, Vec<u8>)> {
        let text = format!(
            "export component View inherits Window {{ out property <float> threshold: {threshold}; }}"
        );
        fs::write(&source, &text)?;
        let compiled = compiler.compile_to(
            &text,
            file,
            None,
            None,
            &opts,
            true,
            &[],
            Some(NativeOutput {
                file: &path,
                runfile: None,
                split: false,
                shards: false,
                files: &[],
                runtime_values: true,
            }),
        )?;
        assert!(compiled.program.parameters.is_none());
        let unit = compiled.outputs(&source.with_extension("rs"))?;
        let manifest = String::from_utf8(unit.manifest)?;
        assert!(manifest.contains("view.values.xra"));
        Ok((
            compiled.program.root.to_string(),
            compiled.program.shared.to_string(),
            fs::read(&path)?,
            fs::read(path.with_extension("values.xra"))?,
        ))
    };
    let old = cook("0.95")?;
    let next = cook("0.94")?;
    assert_eq!(old.0, next.0);
    assert_eq!(old.1, next.1);
    assert_eq!(old.2, next.2);
    assert_ne!(old.3, next.3);
    Ok(())
}

#[test]
fn standalone_view_reads_platform_ranges_and_checks_its_interface() -> Result {
    use std::{io::Cursor, sync::Arc};
    use xrack_assets::native::Source;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("view.xra");
    let mut writer = Writer::create(&path, |_| Err("unexpected image".into()))?;
    writer.values(&vec![(vec![11, 13], vec!["text".into()])])?;
    let interface = writer.finish()?;
    let bytes: Arc<[u8]> = fs::read(path)?.into();
    let source = Source::reopen(bytes.len() as u64, move || Ok(Cursor::new(bytes.clone())));
    assert!(Pack::from_source(source.clone(), interface ^ 1).is_err());
    assert!(Pack::project(source.clone()).is_err());
    Pack::verify_view(source.clone())?;
    let pack = Pack::from_source(source, interface)?;
    pack.verify()?;
    let source = Source::new(42, |_, len| Ok(vec![0; len.saturating_sub(1)]));
    assert!(Pack::from_source(source, interface).is_err());
    let mut writer = Writer::create(&dir.path().join("main.xra"), |_| Err("unused".into()))?;
    writer.mesh_file("missing", "external.xra")?;
    let interface = writer.finish()?;
    let file = Source::file(fs::File::open(dir.path().join("main.xra"))?)?;
    assert!(Pack::from_source(file, interface).is_err());
    Ok(())
}

#[test]
fn portable_project_streams_odd_lengths_and_only_loads_requested_files() -> Result {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use xrack_assets::native::Source;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("world.xra");
    let mut writer = Writer::create(&path, |_| Err("unused".into()))?;
    for name in [
        "",
        "../scene",
        "a/../b",
        "a/./b",
        "/one",
        "x\\y",
        "drive:file",
        "assets//name",
    ] {
        assert!(writer.project_file(name, &b"bad"[..]).is_err());
    }
    let actual: Vec<u8> = (0..(1 << 20) + 13).map(|i| (i * 7) as u8).collect();
    writer.project_file("game.json", &b"{}"[..])?;
    writer.project_file("assets/tower.png", &actual[..])?;
    writer.project_file("assets/empty", &b""[..])?;
    assert!(writer.project_file("assets/tower.png", &b""[..]).is_err());
    let interface = writer.finish()?;
    let bytes = fs::read(&path)?;
    let reads = Arc::new(AtomicUsize::new(0));
    let total = reads.clone();
    let largest = Arc::new(AtomicUsize::new(0));
    let high_water = largest.clone();
    let source = Source::new(bytes.len() as u64, move |offset, len| {
        high_water.fetch_max(len, Ordering::Relaxed);
        total.fetch_add(len, Ordering::Relaxed);
        Ok(bytes[offset as usize..offset as usize + len].to_vec())
    });
    assert!(Pack::verify_view(source.clone()).is_err());
    assert!(Pack::from_source(source.clone(), interface).is_err());
    let independent = xrack_assets::project::ProjectArchive::open(source.clone())?;
    let before = reads.load(Ordering::Relaxed);
    assert!(
        independent
            .file("assets/tower.png", actual.len() - 1)
            .is_err()
    );
    assert!(independent.file("game.json", 1).is_err());
    assert_eq!(
        reads.load(Ordering::Relaxed),
        before,
        "over-budget entries must not be read"
    );
    assert_eq!(independent.file("game.json", 2)?, b"{}");
    assert!(
        independent.file("game.json", 1).is_err(),
        "a prior read cannot bypass a smaller budget"
    );
    assert_eq!(reads.load(Ordering::Relaxed) - before, 2);
    let world = Pack::project(source)?;
    assert_eq!(world.project_file("game.json")?, b"{}");
    assert!(world.project_file("unknown").is_err());
    assert!(world.project_file("assets/empty")?.is_empty());
    assert!(reads.load(Ordering::Relaxed) < 8192);
    let before = reads.load(Ordering::Relaxed);
    for _ in 0..3 {
        assert_eq!(world.project_file("assets/tower.png")?, actual);
    }
    assert_eq!(reads.load(Ordering::Relaxed) - before, actual.len());
    largest.store(0, Ordering::Relaxed);
    world.verify()?;
    assert_eq!(largest.load(Ordering::Relaxed), 256 * 1024);
    let mut damaged = fs::read(&path)?;
    damaged[50] ^= 1;
    fs::write(&path, damaged)?;
    let other = Pack::project(Source::file(fs::File::open(path)?)?)?;
    assert_eq!(other.project_file("game.json")?, b"{}");
    assert!(other.project_file("assets/tower.png").is_err());
    assert!(other.verify().is_err());
    Ok(())
}
