use crate::*;

#[test]
fn styled_text_and_link_callback_match_generated_component() {
    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StyledTextDemo")
        .unwrap();
    let mut generated = layout_ui::StyledTextDemo::new();

    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&scene, &expected);
    let action = xrack_runtime::ControlAction::ActivateTextLink(0);
    assert!(interpreted.control_at(&scene, &[1], action));
    assert!(generated.control_at(&expected, &[1], action));
    assert_eq!(
        interpreted.get("last-link").unwrap(),
        Value::String(generated.get_last_link())
    );
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn styled_text_rejects_a_link_whose_destination_changed_since_render() {
    use xrack_runtime::{ControlAction::ActivateTextLink, StyledText};

    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StyledTextDemo")
        .unwrap();
    let mut generated = layout_ui::StyledTextDemo::new();
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render_shared();
    let document = scene.children[1].styled_text("text").unwrap();
    let mut links = document.links().to_vec();
    links[0].href = "#replacement".into();
    let next = StyledText::from_parts(document.text(), document.runs().to_vec(), links).unwrap();
    interpreted.set("body", next.clone().into()).unwrap();
    generated.set_body(next);

    for (ui, old_scene) in [
        (&mut interpreted as &mut dyn Component, &*scene),
        (&mut generated as &mut dyn Component, &*expected),
    ] {
        assert!(!ui.control_at(old_scene, &[1], ActivateTextLink(0)));
        assert!(!ui.control_at(old_scene, &[1], ActivateTextLink(1)));
    }
    assert_eq!(interpreted.get("last-link"), Ok(String::new().into()));
    assert_eq!(generated.get_last_link(), "");

    let scene = interpreted.try_render().unwrap();
    let expected = generated.render_shared();
    assert!(interpreted.control_at(&scene, &[1], ActivateTextLink(0)));
    assert!(generated.control_at(&expected, &[1], ActivateTextLink(0)));
    assert_eq!(
        interpreted.get("last-link"),
        Ok("#replacement".to_owned().into())
    );
    assert_eq!(generated.get_last_link(), "#replacement");
    assert!(interpreted.control_at(&scene, &[1], ActivateTextLink(1)));
    assert!(generated.control_at(&expected, &[1], ActivateTextLink(1)));
    assert_eq!(
        interpreted.get("last-link"),
        Ok("#manual".to_owned().into())
    );
    assert_eq!(generated.get_last_link(), "#manual");
    assert_same_scene(
        &interpreted.try_render().unwrap(),
        &generated.render_shared(),
    );
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn standalone_mlir_loads_fonts_and_reactive_translations_like_generated_ui() {
    use xrack_runtime::LocaleContext;

    let font_file = standalone_fixture("examples/layout/bundled.xr", "fonts", &["fonts/demo.ttc"]);
    let interpreted = xrack_interpreter::load_mlir_file(&font_file)
        .unwrap()
        .create("BundledFontsDemo")
        .unwrap()
        .try_render()
        .unwrap();
    let generated = bundled_ui::BundledFontsDemo::new().render();
    assert_same_scene(&interpreted, &generated);
    let loaded = interpreted.common.loaded_fonts.as_ref().unwrap().sources();
    let embedded = generated.common.fonts.unwrap().sources();
    assert_eq!(loaded.len(), 1);
    assert!(
        loaded
            .iter()
            .map(|font| font.as_slice())
            .eq(embedded.iter().copied())
    );

    let font_ir = std::fs::read_to_string(&font_file).unwrap();
    for id in ["", "main-window"] {
        let edited = font_ir.replace("id = \"root\"", &format!("id = \"{id}\""));
        assert_ne!(edited, font_ir);
        let module = xrack_compiler::mlir::process(&edited).unwrap();
        let (program, _) =
            Program::from_module_with_file_resources(&module, &font_file, None).unwrap();
        let scene = program.create("BundledFontsDemo").unwrap().render_shared();
        assert_eq!(scene.element_id(), (!id.is_empty()).then_some(id));
        assert_eq!(
            scene.common.loaded_fonts.as_ref().unwrap().sources().len(),
            1
        );

        let filename = font_file.to_str().unwrap();
        let rust = xrack_compiler::generate_rust(&module, filename, None)
            .unwrap()
            .to_string();
        assert!(
            rust.split_whitespace()
                .collect::<String>()
                .contains(".set_embedded_fonts(::core::option::Option::Some(&__XR_FONTS))"),
            "missing font attachment for root ID {id:?}"
        );
    }

    let locale_file = standalone_fixture(
        "examples/tray/tray.xr",
        "locale",
        &[
            "assets/status.svg",
            "i18n/catalog.toml",
            "i18n/en-US.ftl",
            "i18n/zh-CN.ftl",
        ],
    );
    let program = xrack_interpreter::load_mlir_file(&locale_file).unwrap();
    let locale = LocaleContext::default();
    locale.set_locale("en-US").unwrap();
    let mut interpreted = program
        .create_with_locale("TrayWindow", locale.clone())
        .unwrap();
    let mut generated = tray_ui::TrayWindow::new_with_locale(locale.clone());
    let tray = program
        .create_with_locale("TrayDemo", locale.clone())
        .unwrap();
    let generated_tray = tray_ui::TrayDemo::new_with_locale(locale.clone());
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert_same_scene(&tray.try_render().unwrap(), &generated_tray.render());
    assert!(interpreted.dispatch("add", "clicked"));
    assert!(generated.dispatch("add", "clicked"));
    locale.set_locale("zh-CN").unwrap();
    let scene = interpreted.try_render().unwrap();
    assert_eq!(scene.text("title"), Some("XRack · 系统托盘"));
    assert_eq!(
        scene.find("hint").unwrap().text("text"),
        Some("The tray icon stays open when this window closes.")
    );
    assert_eq!(interpreted.get("count"), Ok(Value::Int(1)));
    assert_same_scene(&scene, &generated.render());
    assert_same_scene(&tray.try_render().unwrap(), &generated_tray.render());

    let invalid = r#"
        translations "i18n/catalog.toml";
        export component MissingTranslation inherits Window {
            title <- true ? "Fixed" : @tr("missing-from-default");
        }
    "#;
    let path = locale_file.with_file_name("invalid.mlir");
    let file = path.to_str().unwrap();
    let document = xrack_compiler::parse(invalid).unwrap();
    let module = xrack_compiler::mlir::lower_module(&document, file).unwrap();
    let raw = module.to_mlir();
    std::fs::write(&path, &raw).unwrap();
    let compiler = xrack_compiler::prepare_mlir_preview(&raw, file)
        .err()
        .unwrap();
    let interpreter = xrack_interpreter::load_mlir_file(path).err().unwrap();
    let xrack_compiler::CompilerError::Resources(message) = compiler else {
        panic!("expected a translation resource error");
    };
    assert_eq!(interpreter.to_string(), message);
    assert!(interpreter.to_string().contains("missing-from-default"));

    // The IR is relocatable with its resources. The original source tree
    // is still visible here, so removal proves there is no source-path fallback.
    std::fs::remove_file(locale_file.with_file_name("assets").join("status.svg")).unwrap();
    let error = xrack_interpreter::load_mlir_file(&locale_file)
        .err()
        .unwrap();
    assert!(error.to_string().contains("assets/status.svg"), "{error}");
}

#[test]
fn host_font_sources_are_validated_before_instantiation() {
    use std::collections::BTreeMap;
    use xrack_runtime::LoadedFonts;

    let source = r#"import "fonts/demo.ttc";
        export component App inherits Window {}"#;
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "host-fonts.xr").unwrap();
    let valid = std::fs::read("examples/layout/fonts/demo.ttc").unwrap();
    let generate = |fonts: &[Vec<u8>]| {
        xrack_compiler::codegen::generate_with_assets(&module, &BTreeMap::new(), fonts)
    };
    let load =
        |fonts| Program::from_module_with_resources(&module, None, Some(LoadedFonts::new(fonts)));
    for (invalid, diagnostic) in [
        (b"not a font".to_vec(), "invalid font face 0"),
        (vec![0; 16 * 1024 * 1024 + 1], "font file exceeds 16 MiB"),
    ] {
        let fonts = vec![valid.clone(), invalid];
        let Err(compiled) = generate(&fonts) else {
            panic!("codegen accepted invalid font data");
        };
        let message = compiled.strip_prefix("supplied font 2: ").unwrap();
        assert!(message.starts_with(diagnostic), "{compiled}");
        assert_eq!(
            load(fonts).err(),
            Some(xrack_interpreter::Error::Invalid(compiled))
        );
    }

    assert!(generate(std::slice::from_ref(&valid)).is_ok());
    let program = load(vec![valid.clone()]).unwrap();
    let scene = program.create("App").unwrap().try_render().unwrap();
    assert_eq!(
        scene.common.loaded_fonts.as_ref().unwrap().sources()[0].as_slice(),
        valid
    );
}

#[test]
fn slider_interval_dial_and_wrap_match_compiled_controls() {
    use controls_ui::ControlsDemo;
    use xrack_runtime::RangeAction;

    let mut actual = interpret_controls_fixture("ControlsDemo");
    let mut expected = ControlsDemo::new();
    assert_same_scene(&actual.render(), &expected.render());
    for (path, action) in [
        (&[2, 1][..], RangeAction::SetFraction(0.42)),
        (&[2, 1], RangeAction::Release),
        (&[5, 1, 0], RangeAction::SetValue(92.0)),
        (&[5, 1, 1], RangeAction::CommitFraction(0.27)),
        (&[7, 3], RangeAction::CommitFraction(0.76)),
        (&[7, 4], RangeAction::Step(2)),
        (&[7, 5], RangeAction::Increase),
    ] {
        let scene = actual.render();
        let expected_scene = expected.render();
        assert_eq!(
            actual.adjust_range_at(&scene, path, action),
            expected.adjust_range_at(&expected_scene, path, action)
        );
        assert_same_scene(&actual.render(), &expected.render());
    }
    for (name, value) in [
        ("last-release", Value::Float(expected.get_last_release())),
        (
            "dial-last-release",
            Value::Float(expected.get_dial_last_release()),
        ),
        (
            "released-lower",
            Value::Float(expected.get_released_lower()),
        ),
        (
            "released-upper",
            Value::Float(expected.get_released_upper()),
        ),
        (
            "interval-changes",
            Value::Int(expected.get_interval_changes()),
        ),
        (
            "interval-releases",
            Value::Int(expected.get_interval_releases()),
        ),
    ] {
        assert_eq!(actual.get(name).unwrap(), value);
    }
    actual.set("muted", Value::Bool(true)).unwrap();
    expected.set_muted(true);
    assert!(!actual.adjust_range_at(&actual.render(), &[5, 1, 0], RangeAction::Increase));
    assert!(!expected.adjust_range_at(&expected.render(), &[5, 1, 0], RangeAction::Increase));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn font_picker_uses_layout_catalog_and_commits_the_complete_font_value() {
    use controls_ui::FontPickerDemo;
    use xrack_layout::{Interaction, Size, TextMeasurer};
    use xrack_runtime::{ControlAction, DialogRole, Font, Length, SpinAction, SpinDecimal};

    struct Catalog([String; 2]);
    impl TextMeasurer for Catalog {
        fn measure(&mut self, text: &str, size: f32, width: f32) -> Size {
            FixedText.measure(text, size, width)
        }
        fn font_families(&self) -> &[String] {
            &self.0
        }
    }
    fn prepare(ui: &impl Component) -> std::rc::Rc<Node> {
        xrack_layout::prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(510.0, 430.0),
            &mut Catalog(["Catalog Sans".into(), "Catalog Serif".into()]),
            &Interaction::default(),
        )
        .0
    }

    let mut actual = interpret_controls_fixture("FontPickerDemo");
    let mut expected = FontPickerDemo::new();
    let original = Value::Font(expected.get_selected());
    let popup = [3];
    let family = [3, 0, 0, 0, 1];
    let accept = ControlAction::Dialog(DialogRole::Accept);
    let cancel = ControlAction::Dialog(DialogRole::Reject);
    assert_same_scene(&actual.render(), &expected.render());
    actual.set("picker-open", true.into()).unwrap();
    expected.set_picker_open(true);
    let stale = prepare(&actual);
    let expected_stale = prepare(&expected);
    assert_same_scene(&stale, &expected_stale);
    assert_eq!(
        stale.at_path(&family).unwrap().strings("model"),
        ["sans-serif", "Catalog Sans", "Catalog Serif"]
    );

    assert!(actual.control_at(&stale, &family, ControlAction::Select(2)));
    assert!(expected.control_at(&expected_stale, &family, ControlAction::Select(2)));
    assert!(actual.control_at(&actual.render(), &popup, cancel));
    assert!(expected.control_at(&expected.render(), &popup, cancel));
    assert_eq!(actual.get("selected").unwrap(), original);
    actual.set("picker-open", true.into()).unwrap();
    expected.set_picker_open(true);
    assert_same_scene(&prepare(&actual), &prepare(&expected));
    assert!(!actual.control_at(&stale, &popup, accept));
    assert!(!expected.control_at(&expected_stale, &popup, accept));

    for (path, action) in [
        (family, ControlAction::Select(2)),
        (
            [3, 0, 0, 1, 1],
            ControlAction::Spin(SpinAction::CommitDecimal(SpinDecimal::new(31.5).unwrap())),
        ),
        (
            [3, 0, 0, 2, 1],
            ControlAction::Spin(SpinAction::Commit(750)),
        ),
        ([3, 0, 0, 3, 1], ControlAction::Select(1)),
    ] {
        assert!(actual.control_at(&prepare(&actual), &path, action));
        assert!(expected.control_at(&prepare(&expected), &path, action));
        assert_same_scene(&prepare(&actual), &prepare(&expected));
    }
    assert_eq!(actual.get("selected").unwrap(), original);
    assert!(actual.control_at(&actual.render(), &popup, accept));
    assert!(expected.control_at(&expected.render(), &popup, accept));
    assert_eq!(
        actual.get("accepted-font").unwrap(),
        Value::Font(Font {
            family: "Catalog Serif".into(),
            size: Length(31.5),
            weight: 750,
            italic: true,
        })
    );
    assert_eq!(actual.get("cancels").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn text_submission_rechecks_the_live_draft_and_constraints() {
    use xrack_runtime::InputType;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RoutedEditorParity")
        .unwrap();
    let mut generated = expressions_ui::RoutedEditorParity::new();
    let field = [0, 0];

    for (shown, live, mode, limit, separator, accepted) in [
        ("123", "123", InputType::Text, 2, ".", false),
        ("abc", "abc", InputType::Number, 12, ".", false),
        ("1.5", "1.5", InputType::Decimal, 12, ",", false),
        ("12", "abc", InputType::Number, 12, ".", false),
        ("-", "-", InputType::Decimal, 12, ".", false),
        ("12", "34", InputType::Number, 12, ".", true),
        ("1,5", "1,5", InputType::Decimal, 12, ",", true),
    ] {
        interpreted.set("mode", InputType::Text.into()).unwrap();
        generated.set_mode(InputType::Text);
        interpreted.set("limit", 12_i64.into()).unwrap();
        generated.set_limit(12);
        interpreted.set("value", shown.to_owned().into()).unwrap();
        generated.set_value(shown.to_owned());
        let actual_scene = interpreted.render_shared();
        let expected_scene = generated.render_shared();

        interpreted.set("mode", mode.into()).unwrap();
        generated.set_mode(mode);
        interpreted.set("limit", limit.into()).unwrap();
        generated.set_limit(limit);
        interpreted
            .set("separator", separator.to_owned().into())
            .unwrap();
        generated.set_separator(separator.to_owned());
        interpreted.set("value", live.to_owned().into()).unwrap();
        generated.set_value(live.to_owned());

        assert_eq!(
            interpreted.dispatch_at(&actual_scene, &field, "accepted"),
            accepted,
            "interpreted draft {shown:?} with {mode:?}, limit {limit} and value {live:?}"
        );
        assert_eq!(
            generated.dispatch_at(&expected_scene, &field, "accepted"),
            accepted,
            "compiled draft {shown:?} with {mode:?}, limit {limit} and value {live:?}"
        );
        let submitted = if accepted { live } else { "" };
        assert_eq!(
            interpreted.get("submitted"),
            Ok(submitted.to_owned().into())
        );
        assert_eq!(generated.get_submitted(), submitted);
    }
    assert_eq!(interpreted.take_error(), None);
}
