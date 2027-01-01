use crate::*;

#[test]
fn mixed_color_and_brush_operands_match_before_and_after_optimization() {
    use xrack_runtime::{Brush, Color, GradientStop};

    let raw = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let interpret = |module: &xrack_compiler::mlir::Module| {
        Program::from_module(module)
            .unwrap()
            .create("BrushPromotionParity")
            .unwrap()
    };
    let unoptimized = interpret(&raw);
    let optimized = interpret(&raw.optimize().unwrap());
    let mut generated = expressions_ui::BrushPromotionParity::new();
    let red = Brush::Solid(Color(0xff0000ff));
    let check = |first: &Brush,
                 second: &Brush,
                 equal: bool,
                 generated: &expressions_ui::BrushPromotionParity| {
        assert_eq!(&generated.get_first(), first);
        assert_eq!(&generated.get_second(), second);
        assert_eq!(
            (generated.get_left(), generated.get_right()),
            (equal, !equal)
        );
        for ui in [&unoptimized, &optimized] {
            assert_eq!(ui.get("first"), Ok(Value::Brush(first.clone())));
            assert_eq!(ui.get("second"), Ok(Value::Brush(second.clone())));
            assert_eq!(ui.get("left"), Ok(Value::Bool(equal)));
            assert_eq!(ui.get("right"), Ok(Value::Bool(!equal)));
            assert_same_scene(&ui.try_render().unwrap(), &generated.render());
        }
    };
    check(&red, &red, true, &generated);

    let gradient = Brush::Linear {
        angle_degrees: 45.0,
        stops: [
            GradientStop {
                color: Color(0xff0000ff),
                offset: 0.0,
            },
            GradientStop {
                color: Color(0x0000ffff),
                offset: 1.0,
            },
        ]
        .into(),
    };
    for ui in [&unoptimized, &optimized] {
        ui.set("paint", Value::Brush(gradient.clone())).unwrap();
    }
    generated.set_paint(gradient.clone());
    check(&red, &gradient, false, &generated);
    for ui in [&unoptimized, &optimized] {
        ui.set("use-color", false.into()).unwrap();
    }
    generated.set_use_color(false);
    check(&gradient, &red, false, &generated);
}

#[test]
fn equivalent_image_writes_keep_the_same_scene_in_both_backends() {
    use std::rc::Rc;
    use xrack_runtime::Image;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("FixedImageUpdates")
        .unwrap();
    let mut generated = expressions_ui::FixedImageUpdates::new();
    let before = actual.render_shared();
    let expected_before = generated.render_shared();

    actual.set("picture", Value::Image(Image::Empty)).unwrap();
    generated.set_picture(Image::Empty);
    assert!(!generated.scene_dirty());
    assert!(!actual.scene_dirty());
    assert!(Rc::ptr_eq(&expected_before, &generated.render_shared()));
    assert!(Rc::ptr_eq(&before, &actual.render_shared()));
}

#[test]
fn gradient_scene_matches_generated_gallery_after_accent_change() {
    let source = include_str!("../../../../examples/painting/gallery.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "gallery.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("Gallery")
        .unwrap();
    let mut generated = painting_ui::Gallery::new();

    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert!(interpreted.dispatch("toggle", "clicked"));
    assert!(generated.dispatch("toggle", "clicked"));
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn static_input_paths_sample_each_state_once_per_component() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use xrack_runtime::RangeAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("InputPathPredicateParity")
        .unwrap();
    let mut expected = expressions_ui::InputPathPredicateParity::new();
    let blocked = Rc::new(Cell::new(0));
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let expected_reads = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("blocked", {
            let blocked = blocked.clone();
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*tag);
                Ok(Some((blocked.get() == *tag).into()))
            })
        })
        .unwrap();
    expected.on_blocked({
        let blocked = blocked.clone();
        let reads = expected_reads.clone();
        move |tag| {
            reads.borrow_mut().push(tag);
            blocked.get() == tag
        }
    });
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    actual_reads.take();
    expected_reads.take();
    let path = [0, 0, 0];
    for (tag, value, allowed, reads) in [
        (0, 20.0, true, &[1, 2][..]),
        (1, 25.0, false, &[1]),
        (2, 30.0, false, &[1, 2]),
        (0, 40.0, true, &[1, 2]),
    ] {
        blocked.set(tag);
        assert_eq!(
            actual.adjust_range_at(&actual_scene, &path, RangeAction::SetValue(value)),
            allowed
        );
        assert_eq!(
            expected.adjust_range_at(&expected_scene, &path, RangeAction::SetValue(value)),
            allowed
        );
        assert_eq!(actual_reads.take(), reads);
        assert_eq!(expected_reads.take(), reads);
    }
    assert_eq!(actual.get("changes"), Ok(2_i64.into()));
    assert_eq!(expected.get_changes(), 2);
    assert_eq!(actual.get("latest"), Ok(40.0.into()));
    assert_eq!(expected.get_latest(), 40.0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn visual_state_predicates_run_at_the_declaration_on_each_scene_rebuild() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StateOrderParity")
        .unwrap();
    let mut generated = expressions_ui::StateOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("condition", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(mode)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push("condition");
                Ok(Some((*mode == 1).into()))
            })
        })
        .unwrap();
    interpreted
        .on("label", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                calls.borrow_mut().push("label");
                Ok(Some(args[0].clone()))
            })
        })
        .unwrap();
    generated.on_condition({
        let calls = expected_calls.clone();
        move |mode| {
            calls.borrow_mut().push("condition");
            mode == 1
        }
    });
    generated.on_label({
        let calls = expected_calls.clone();
        move |caption| {
            calls.borrow_mut().push("label");
            caption
        }
    });

    for caption in ["Before", "After"] {
        interpreted
            .set("caption", Value::String(caption.into()))
            .unwrap();
        generated.set_caption(caption.into());
        let actual = interpreted.try_render().unwrap();
        let expected = generated.render();
        assert_same_scene(&actual, &expected);
        assert_eq!(
            actual.find("target").unwrap().text("text"),
            Some("Selected")
        );
        assert_eq!(expected_calls.take(), ["condition", "label"]);
        assert_eq!(actual_calls.take(), ["condition", "label"]);
    }
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert!(expected_calls.take().is_empty());
    assert!(actual_calls.take().is_empty());

    // A binding can invalidate the predicate while the same scene is being built.
    interpreted
        .on("label", {
            let owner = Cell::new(Some(interpreted.clone()));
            Rc::new(move |args| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("mode", 0_i64.into())
                        .map_err(|error| error.to_string())?;
                }
                Ok(Some(args[0].clone()))
            })
        })
        .unwrap();
    generated.on_label({
        let owner = generated.as_weak();
        move |caption| {
            owner.upgrade().unwrap().set_mode(0);
            caption
        }
    });
    let actual = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&actual, &expected);
    assert_eq!(
        actual.find("target").unwrap().text("text"),
        Some("Selected")
    );
    assert_eq!(interpreted.get("mode"), Ok(0_i64.into()));
    assert_eq!(generated.get_mode(), 0);

    let actual = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&actual, &expected);
    assert_eq!(actual.find("target").unwrap().text("text"), Some("Base"));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn exported_mlir_resolves_source_resources_from_a_different_output_directory() {
    use std::{fs, path::PathBuf};

    let directory = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!(
            "xrack-mlir-{}-relocated-assets",
            std::process::id()
        ));
    let source_dir = directory.join("src");
    let output_dir = directory.join("out/ir");
    fs::create_dir_all(source_dir.join("fonts")).unwrap();
    fs::create_dir_all(source_dir.join("i18n")).unwrap();
    fs::create_dir_all(&output_dir).unwrap();
    fs::copy(
        "examples/layout/fonts/sample.xr",
        source_dir.join("fonts/sample.xr"),
    )
    .unwrap();
    let font = source_dir.join("fonts/demo.ttc");
    fs::copy("examples/layout/fonts/demo.ttc", &font).unwrap();
    let image = source_dir.join("landscape.png");
    fs::copy("examples/media/assets/landscape.png", &image).unwrap();
    let catalog = source_dir.join("i18n/catalog.toml");
    let messages = source_dir.join("i18n/en.ftl");
    fs::write(
        &catalog,
        "default = \"en-US\"\n[locales]\nen-US = \"en.ftl\"\n",
    )
    .unwrap();
    fs::write(&messages, "title = Relocated assets\n").unwrap();

    let source = r#"
        translations "i18n/catalog.toml";
        import { FontSample } from "fonts/sample.xr";
        export component App inherits Window {
            title <- @tr("title");
            image := Image { source <- @image-url("landscape.png"); }
            empty := Image { source <- @image-url(""); }
            FontSample {}
        }
    "#;
    let file = source_dir.join("app.xr");
    let filename = file.to_str().unwrap();
    let output = output_dir.join("app.mlir");
    let assets = [font, image, catalog, messages];
    let doc = xrack_compiler::parse_document(source, filename, None).unwrap();
    let expected_rust = xrack_compiler::generate_document(&doc, filename, Some(&assets)).unwrap();
    let exported = xrack_compiler::export_mlir_to(&doc, filename, Some(&assets), &output).unwrap();
    fs::write(&output, &exported).unwrap();

    let module = xrack_compiler::mlir::Module::parse(&exported).unwrap();
    let exported_fonts = module
        .operations()
        .find(|op| op.name() == "xr.font")
        .unwrap();
    assert_eq!(
        exported_fonts.attribute("path"),
        Some("../../src/fonts/demo.ttc")
    );
    assert!(exported_fonts.source_file().unwrap().ends_with("sample.xr"));
    let output_name = output.to_str().unwrap();
    let exported_rust =
        xrack_compiler::generate_rust(&module.optimize().unwrap(), output_name, Some(&assets))
            .unwrap();
    assert_eq!(exported_rust.to_string(), expected_rust.to_string());

    let locale = xrack_runtime::LocaleContext::default();
    locale.set_locale("en-US").unwrap();
    let instance = xrack_interpreter::load_mlir_file(&output)
        .unwrap()
        .create_with_locale("App", locale)
        .unwrap();
    let scene = instance.try_render().unwrap();
    assert_eq!(scene.text("title"), Some("Relocated assets"));
    assert_eq!(
        scene.common.loaded_fonts.as_ref().unwrap().sources().len(),
        1
    );
    let image = scene.find("image").unwrap().image_asset("source");
    assert!(matches!(image, Some(xrack_runtime::ImageAsset::Loaded(_))));
    assert_eq!(
        scene.find("empty").unwrap().image_asset("source"),
        Some(xrack_runtime::ImageAsset::default()),
    );
}

#[test]
fn backends_reject_unverified_module_before_resolving_resources() {
    let source = r#"
        translations "first.toml";
        translations "second.toml";
        export component App inherits Window {}
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::mlir::lower_module(&document, "invalid-module.xr").unwrap();
    let diagnostic = module.verify().unwrap_err();
    assert!(diagnostic.contains("only one translation catalog can be declared"));
    let Err(compiled) = xrack_compiler::codegen::generate(&module) else {
        panic!("codegen accepted an unverified module");
    };
    assert_eq!(compiled, diagnostic);
    assert_eq!(
        Program::from_module(&module).err(),
        Some(xrack_interpreter::Error::Invalid(diagnostic.clone()))
    );
    let Err(error) = xrack_compiler::generate_rust(&module, "invalid-module.xr", None) else {
        panic!("file-backed codegen accepted an unverified module");
    };
    assert!(matches!(error, xrack_compiler::CompilerError::Mlir(message) if message == diagnostic));
    assert_eq!(
        Program::from_module_with_file_resources(&module, "invalid-module.xr", None).err(),
        Some(xrack_interpreter::Error::Invalid(diagnostic))
    );
}

#[test]
fn missing_module_resources_fail_at_load_with_the_codegen_diagnostic() {
    use xrack_interpreter::Error;

    for (source, message) in [
        (
            r#"export component App inherits Window {
                Image { source <- @image-url("missing.svg"); }
            }"#,
            "unresolved image \"missing.svg\"",
        ),
        (
            r#"import "fonts/demo.ttc";
            export component App inherits Window {}"#,
            "unresolved font \"fonts/demo.ttc\"",
        ),
        (
            r#"translations "i18n/catalog.toml";
            export component App inherits Window { title <- @tr("title"); }"#,
            "@tr requires a translation catalog",
        ),
        (
            r#"translations "i18n/catalog.toml";
            export component App inherits Window { title <- I18n.locale(); }"#,
            "unresolved translation catalog \"i18n/catalog.toml\"",
        ),
    ] {
        let document = xrack_compiler::parse(source).unwrap();
        let module = xrack_compiler::lower(&document, "resources.xr").unwrap();
        assert_eq!(
            xrack_compiler::codegen::generate(&module).unwrap_err(),
            message
        );
        assert_eq!(
            Program::from_module(&module).err(),
            Some(Error::Invalid(message.into()))
        );
        assert_eq!(
            xrack_interpreter::load_mlir(&module.to_mlir()).err(),
            Some(Error::Invalid(message.into()))
        );
    }
}

#[test]
fn missing_imported_image_reports_its_source_in_compiler_and_interpreter() {
    use std::fs;

    let directory = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join(format!("xrack-import-image-{}", std::process::id()));
    let dependency = directory.join("parts/picture.xr");
    fs::create_dir_all(dependency.parent().unwrap()).unwrap();
    fs::write(
        &dependency,
        "export component Picture inherits Image {\n    source <- @image-url(\"missing.svg\");\n}",
    )
    .unwrap();
    let path = directory.join("app.xr");
    let filename = path.to_str().unwrap();
    let source = r#"import { Picture } from "parts/picture.xr";
        export component App inherits Window { Picture {} }
    "#;
    let compiled = xrack_compiler::compile(source, filename).err().unwrap();
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default()).unwrap();
    let error = Program::from_module_with_file_resources(&preview.module, &path, None)
        .err()
        .unwrap();
    assert_eq!(error.to_string(), compiled.to_string());
    let text = path.with_extension("mlir");
    fs::write(&text, preview.module.to_mlir()).unwrap();
    assert_eq!(xrack_interpreter::load_mlir_file(text).err(), Some(error));
    assert!(
        compiled.to_string().contains("parts/picture.xr:2:"),
        "{compiled}"
    );
    assert!(
        compiled.to_string().contains("parts/missing.svg"),
        "{compiled}"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn host_resources_report_image_errors_before_path_errors_in_both_backends() {
    use std::collections::BTreeMap;
    use xrack_compiler::codegen::{EmbeddedImage, generate_with_images};
    use xrack_runtime::{ImageAsset, ImageFormat, LoadedImage};

    let source = r#"export component App inherits Window {
        Path { commands <- "M0 0 L10"; }
        Image { source <- @image-url("frame.svg"); }
    }"#;
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "host-resource-order.xr").unwrap();
    let url = "frame.svg";
    for (source, expected) in [
        (None, "unresolved image"),
        (Some(b"invalid SVG".as_slice()), "image \"frame.svg\":"),
        (
            Some(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#.as_slice()),
            "invalid Path commands",
        ),
    ] {
        let embedded: BTreeMap<_, _> = source
            .map(|bytes| EmbeddedImage::Static {
                format: ImageFormat::Svg,
                size: [16, 16],
                bytes: bytes.to_vec(),
            })
            .into_iter()
            .map(|image| (url.into(), image))
            .collect();
        let loaded = source
            .map(|bytes| LoadedImage::new(ImageFormat::Svg, bytes.to_vec(), [16, 16]))
            .into_iter()
            .map(|image| (url.into(), ImageAsset::Loaded(image)))
            .collect();
        let compiled = generate_with_images(&module, &embedded).unwrap_err();
        assert!(compiled.contains(expected), "{compiled}");
        assert_eq!(
            Program::from_module_with_assets(&module, None, None, loaded).err(),
            Some(xrack_interpreter::Error::Invalid(compiled))
        );
    }
}

#[test]
fn effectful_host_callbacks_reject_reentry_and_allow_replacement() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    let actual = callback_replacement_fixture();
    let mut generated = expressions_ui::CallbackReplacementParity::new();
    actual
        .on_mut("advance", {
            let owner = actual.as_weak();
            let mut reenter = true;
            let mut calls = 0_i64;
            move |_| {
                calls += 1;
                if std::mem::take(&mut reenter) {
                    owner
                        .upgrade()
                        .unwrap()
                        .invoke("advance", &[])
                        .map_err(|error| error.to_string())
                } else {
                    Ok(Some((calls * 5).into()))
                }
            }
        })
        .unwrap();
    generated.on_advance({
        let owner = generated.as_weak();
        let mut reenter = true;
        let mut calls = 0;
        move || {
            calls += 1;
            if std::mem::take(&mut reenter) {
                owner.upgrade().unwrap().invoke_advance()
            } else {
                calls * 5
            }
        }
    });
    let panic = catch_unwind(AssertUnwindSafe(|| generated.invoke_advance())).unwrap_err();
    let diagnostic = "effectful host callback is already running";
    assert_eq!(
        panic.downcast_ref::<String>().map(String::as_str),
        Some(diagnostic)
    );
    let error = actual.invoke("advance", &[]).unwrap_err();
    assert!(error.to_string().contains(diagnostic), "{error}");
    assert_eq!(actual.get("steps"), Ok(generated.get_steps().into()));
    assert_eq!(generated.get_steps(), 2);
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(10.into())));
    assert_eq!(generated.invoke_advance(), 10);

    actual
        .on_mut("advance", {
            let owner = actual.as_weak();
            move |_| {
                let owner = owner.upgrade().unwrap();
                owner.on_mut("advance", |_| Ok(Some(20.into()))).unwrap();
                owner
                    .invoke("advance", &[])
                    .map_err(|error| error.to_string())
            }
        })
        .unwrap();
    generated.on_advance({
        let owner = generated.as_weak();
        move || {
            let mut owner = owner.upgrade().unwrap();
            owner.on_advance(|| 20);
            owner.invoke_advance()
        }
    });
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(20.into())));
    assert_eq!(generated.invoke_advance(), 20);
    assert_eq!(actual.get("steps"), Ok(generated.get_steps().into()));
    assert_eq!(generated.get_steps(), 5);

    let error = actual
        .on_mut("probe", |_| panic!("pure callback registration must fail"))
        .unwrap_err();
    assert!(error.to_string().contains("pure callback root.probe"));
    assert_eq!(actual.invoke("probe", &[]), Ok(Some(0.into())));

    actual
        .on("probe", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                let Some(owner) = owner.take() else {
                    return Ok(Some(30.into()));
                };
                owner
                    .invoke("probe", &[])
                    .map_err(|error| error.to_string())
            })
        })
        .unwrap();
    generated.on_probe({
        let owner = generated.as_weak();
        let reenter = Cell::new(true);
        move || {
            if reenter.replace(false) {
                owner.upgrade().unwrap().invoke_probe()
            } else {
                30
            }
        }
    });
    assert_eq!(actual.invoke("probe", &[]), Ok(Some(30.into())));
    assert_eq!(generated.invoke_probe(), 30);
}

#[test]
fn application_window_body_metrics_and_close_policy_match_compiled_mode() {
    use navigation_ui::ApplicationWindowDemo;
    use xrack_layout::{Interaction, LayoutObservers, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/navigation/navigation.xr"),
        "navigation.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ApplicationWindowDemo")
        .unwrap();
    let mut expected = ApplicationWindowDemo::new();

    let input = Interaction::default();
    let size = Size::new(640.0, 400.0);
    let mut actual_observers = LayoutObservers::default();
    let mut expected_observers = LayoutObservers::default();
    let mut heights = Vec::new();
    for show_header in [true, false] {
        actual.set("show-header", Value::Bool(show_header)).unwrap();
        expected.set_show_header(show_header);
        let (actual_scene, actual_layout) = prepare_list(&actual, &input, size);
        let (expected_scene, expected_layout) = prepare_list(&expected, &input, size);
        assert!(actual_scene.application_window && expected_scene.application_window);
        actual_observers.sync(&actual_scene, &actual_layout);
        expected_observers.sync(&expected_scene, &expected_layout);
        assert_eq!(
            actual.get("body-width").unwrap(),
            Value::Length(expected.get_body_width())
        );
        let height = expected.get_body_height();
        assert_eq!(actual.get("body-height").unwrap(), Value::Length(height));
        assert_same_scene(&actual.render(), &expected.render());
        heights.push(height.0);
    }
    assert!(heights[1] > heights[0]);

    actual.set("allow-close", Value::Bool(false)).unwrap();
    expected.set_allow_close(false);
    assert!(!actual.close_requested() && !expected.close_requested());
    assert_eq!(
        actual.get("close-attempts").unwrap(),
        Value::Int(expected.get_close_attempts())
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn color_picker_reuses_hex_validation_and_hsv_and_channel_drafts() {
    use controls_ui::ColorDemo;
    use xrack_runtime::{Color, ControlAction, DialogRole, RangeAction, SpinAction};

    let mut actual = interpret_controls_fixture("ColorDemo");
    let mut expected = ColorDemo::new();
    let original = Value::Color(Color(0x4080c080));
    let dialog = [5];
    let hex = [5, 0, 0, 0, 1];
    let accept = ControlAction::Dialog(DialogRole::Accept);
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    actual.set("picker-open", true.into()).unwrap();
    expected.set_picker_open(true);
    let stale = actual.render();
    let expected_stale = expected.render();
    assert_same_scene(&stale, &expected_stale);
    assert!(actual.edit_at(&stale, &hex, "#12".into()));
    assert!(expected.edit_at(&expected_stale, &hex, "#12".into()));
    assert!(!actual.edit_at(&stale, &hex, "#010203FF".into()));
    assert!(!expected.edit_at(&expected_stale, &hex, "#010203FF".into()));
    assert_same_scene(&actual.render(), &expected.render());
    assert!(!actual.control_at(&actual.render(), &dialog, accept));
    assert!(!expected.control_at(&expected.render(), &dialog, accept));
    assert!(actual.control_at(&actual.render(), &dialog, cancel));
    assert!(expected.control_at(&expected.render(), &dialog, cancel));
    assert_eq!(actual.get("selected").unwrap(), original);

    actual.set("alpha-visible", false.into()).unwrap();
    actual.set("plane-visible", true.into()).unwrap();
    actual.set("picker-open", true.into()).unwrap();
    expected.set_alpha_visible(false);
    expected.set_plane_visible(true);
    expected.set_picker_open(true);
    assert!(!actual.control_at(&stale, &dialog, accept));
    assert!(!expected.control_at(&expected_stale, &dialog, accept));
    for (path, action) in [
        ([5, 0, 0, 5, 0], RangeAction::SetPoint { x: 0.75, y: 0.6 }),
        ([5, 0, 0, 5, 1], RangeAction::SetValue(120.0)),
        ([5, 0, 0, 1, 1], RangeAction::SetValue(32.0)),
    ] {
        assert!(actual.adjust_range_at(&actual.render(), &path, action));
        assert!(expected.adjust_range_at(&expected.render(), &path, action));
        assert_same_scene(&actual.render(), &expected.render());
    }
    let spin = ControlAction::Spin(SpinAction::Step(2));
    assert!(actual.control_at(&actual.render(), &[5, 0, 0, 3, 2], spin));
    assert!(expected.control_at(&expected.render(), &[5, 0, 0, 3, 2], spin));
    assert_eq!(actual.get("selected").unwrap(), original);
    assert!(actual.control_at(&actual.render(), &dialog, accept));
    assert!(expected.control_at(&expected.render(), &dialog, accept));
    let selected = expected.get_selected();
    assert_eq!(selected.0 & 0xff, 0x80);
    assert_eq!(actual.get("selected").unwrap(), Value::Color(selected));
    assert_eq!(
        actual.get("accepted-color").unwrap(),
        Value::Color(selected)
    );
    assert_eq!(actual.get("cancels").unwrap(), Value::Int(1));

    actual.set("alpha-visible", true.into()).unwrap();
    actual.set("picker-open", true.into()).unwrap();
    expected.set_alpha_visible(true);
    expected.set_picker_open(true);
    assert!(actual.edit_at(&actual.render(), &hex, "#12AB349A".into()));
    assert!(expected.edit_at(&expected.render(), &hex, "#12AB349A".into()));
    assert!(actual.control_at(&actual.render(), &dialog, accept));
    assert!(expected.control_at(&expected.render(), &dialog, accept));
    assert_eq!(
        actual.get("accepted-color").unwrap(),
        Value::Color(Color(0x12ab349a))
    );
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn color_picker_rejects_accept_from_before_the_hex_format_changed() {
    use controls_ui::ColorDemo;
    use xrack_runtime::{Color, ControlAction, DialogRole};

    let mut interpreted = interpret_controls_fixture("ColorDemo");
    let mut generated = ColorDemo::new();
    let dialog = [5];
    let hex = [5, 0, 0, 0, 1];
    let accept = ControlAction::Dialog(DialogRole::Accept);

    interpreted.set("picker-open", true.into()).unwrap();
    generated.set_picker_open(true);
    assert!(interpreted.edit_at(&interpreted.render_shared(), &hex, "#12".into()));
    assert!(generated.edit_at(&generated.render_shared(), &hex, "#12".into()));
    let stale = interpreted.render_shared();
    let generated_stale = generated.render_shared();

    interpreted.set("alpha-visible", false.into()).unwrap();
    generated.set_alpha_visible(false);
    let actual = interpreted.control_at(&stale, &dialog, accept);
    let compiled = generated.control_at(&generated_stale, &dialog, accept);
    assert_eq!([actual, compiled], [false, false]);
    assert_eq!(interpreted.get("picker-open"), Ok(true.into()));
    assert!(generated.get_picker_open());
    assert_eq!(interpreted.get("accepts"), Ok(0_i64.into()));
    assert_eq!(generated.get_accepts(), 0);

    let fresh = interpreted.render_shared();
    let generated_fresh = generated.render_shared();
    assert_same_scene(&fresh, &generated_fresh);
    assert!(interpreted.control_at(&fresh, &dialog, accept));
    assert!(generated.control_at(&generated_fresh, &dialog, accept));
    let original = Color(0x4080c080);
    assert_eq!(interpreted.get("accepted-color"), Ok(original.into()));
    assert_eq!(generated.get_accepted_color(), original);
    assert_eq!(interpreted.get("accepts"), Ok(1_i64.into()));
    assert_eq!(generated.get_accepts(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn prepared_frame_follows_live_rows_and_rejects_replaced_instances_in_both_backends() {
    use xrack_layout::{
        FrameCache, Interaction, Size, ViewportObservers, prepare_scene_with_input,
    };
    use xrack_runtime::{GeometryMetric, Length, RoutedEvent, VecModel};

    fn exercise<C: Component>(
        mut component: C,
        labels: VecModel<String>,
        events: impl Fn(&C) -> String,
    ) {
        let size = Size::new(260.0, 100.0);
        let mut input = Interaction::default();
        let mut cache = FrameCache::default();
        let mut observers = ViewportObservers::default();
        let mut prepare = |ui: &C, input: &Interaction| {
            cache.prepare(ui.render_shared(), size, input, |scene| {
                prepare_scene_with_input(ui, scene, size, &mut ui_driver::FixedText, input)
            })
        };
        let first = prepare(&component, &input);
        let list = &first.scene().children[0];
        assert!(list.children.len() < list.list_view().metrics.unwrap().row_count);
        let path = [0, 0, 0, 0];
        let captured = input
            .accessibility_target(first.scene(), first.layout(), &path)
            .unwrap();
        assert!(captured.mounted_item().is_some());
        input.focus_target(first.scene(), first.layout(), captured.clone());
        let geometry = first
            .resolve_target(&captured)
            .unwrap()
            .node
            .geometry_handle()
            .unwrap();
        observers.sync_frame(&first);
        assert!(geometry.ready());
        assert_eq!(geometry.read(GeometryMetric::LayoutWidth), Length(120.0));
        let first_y = geometry.read(GeometryMetric::WindowY);

        assert!(labels.move_row(0, 1));
        let moved = prepare(&component, &input);
        input.reconcile_frame(&moved, None);
        observers.sync_frame(&moved);
        let current = moved.resolve_target(&captured).unwrap();
        assert_ne!(current.path.as_ref(), path);
        assert_eq!(input.focused.as_ref().unwrap().path, current.path.as_ref());
        assert_eq!(
            input.focused.as_ref().unwrap().mounted_item(),
            captured.mounted_item()
        );
        assert_eq!(current.node.geometry_handle().unwrap(), geometry);
        let moved_y = geometry.read(GeometryMetric::WindowY);
        assert_ne!(first_y, moved_y);
        observers.sync_frame(&first);
        assert_eq!(geometry.read(GeometryMetric::WindowY), moved_y);
        assert!(moved.dispatch(&mut component, &captured, RoutedEvent::Dispatch("accepted")));
        assert_eq!(events(&component), "A@1;");

        assert_eq!(labels.remove(1).as_deref(), Some("A"));
        assert!(labels.insert(1, "A".into()));
        let replacement = prepare(&component, &input);
        input.reconcile_frame(&replacement, None);
        observers.sync_frame(&replacement);
        assert!(replacement.resolve_target(&captured).is_none());
        assert!(first.resolve_target(&captured).is_none());
        assert!(!replacement.dispatch(
            &mut component,
            &captured,
            RoutedEvent::Dispatch("accepted")
        ));
        assert!(!first.dispatch(&mut component, &captured, RoutedEvent::Dispatch("accepted")));
        assert_eq!(events(&component), "A@1;");
        assert!(!geometry.ready());

        // Retaining both a handle and an older frame cannot revive an unmounted item.
        ViewportObservers::default().sync_frame(&first);
        observers.sync_frame(&moved);
        assert!(!geometry.ready());
        let current = replacement.scene().at_path(&current.path).unwrap();
        assert_eq!(current.element_id(), Some("editor"));
        assert_ne!(
            current.mounted_item().map(xrack_runtime::MountedItem::id),
            captured.mounted_item()
        );
        assert!(current.geometry_handle().unwrap().ready());
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("FrameMountParity")
        .unwrap();
    let model = interpreted.string_model("labels").unwrap();
    exercise(interpreted, model, |ui| match ui.get("events").unwrap() {
        Value::String(value) => value,
        value => panic!("unexpected events value {value:?}"),
    });

    let generated = expressions_ui::FrameMountParity::new();
    let model = generated.model_labels();
    exercise(generated, model, |ui| ui.get_events());
}
