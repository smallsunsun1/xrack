use crate::*;

#[test]
fn nested_builtin_fields_match_generated_rust_and_follow_input_updates() {
    use xrack_runtime::{
        Date, Font, KeyEvent, KeyModifiers, Length, PointerButton, PointerEvent, RecordValue, Time,
        TouchPoint, WheelEvent,
    };

    let raw = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let interpret = |module: &xrack_compiler::mlir::Module| {
        Program::from_module(module)
            .unwrap()
            .create("BuiltinFieldParity")
            .unwrap()
    };
    let unoptimized = interpret(&raw);
    let optimized = interpret(&raw.optimize().unwrap());
    let mut generated = expressions_ui::BuiltinFieldParity::new();
    for id in [19_i64, 42] {
        let key = KeyEvent {
            text: format!("key-{id}"),
            modifiers: KeyModifiers {
                shift: id == 19,
                ..Default::default()
            },
            ..Default::default()
        };
        let modifiers = KeyModifiers {
            meta: true,
            ..Default::default()
        };
        let wheel = WheelEvent {
            delta_x: Length(-2.5),
            lines_y: 3.5,
            ..Default::default()
        };
        let pointer = PointerEvent {
            button: PointerButton::Secondary,
            is_touch: id == 19,
            touch_finger_id: id,
            ..Default::default()
        };
        let point = TouchPoint {
            start_y: Length(12.0),
            inside: true,
            ..Default::default()
        };
        let date = Date::new(2026, 11, 13).unwrap();
        let time = Time::new(9, 45, id).unwrap();
        let font = Font {
            family: "serif".into(),
            size: Length(18.0),
            weight: 600,
            italic: true,
        };

        for ui in [&unoptimized, &optimized] {
            let Value::Record(snapshot) = ui.get("snapshot").unwrap() else {
                panic!("expected an input snapshot");
            };
            let mut fields: std::collections::BTreeMap<_, _> = snapshot
                .fields()
                .map(|(name, value)| (name.to_owned(), value.clone()))
                .collect();
            fields.extend([
                ("key".into(), Value::KeyEvent(key.clone())),
                ("modifiers".into(), Value::KeyModifiers(modifiers)),
                ("wheel".into(), Value::WheelEvent(wheel)),
                ("pointer".into(), Value::PointerEvent(pointer)),
                ("point".into(), Value::TouchPoint(point)),
            ]);
            ui.set(
                "snapshot",
                Value::Record(RecordValue::new(snapshot.name(), fields)),
            )
            .unwrap();
            ui.set("date", date.into()).unwrap();
            ui.set("time", time.into()).unwrap();
            ui.set("font", font.clone().into()).unwrap();
        }
        generated.set_snapshot(expressions_ui::InputSnapshotParity {
            key,
            modifiers,
            wheel,
            pointer,
            point,
            ..Default::default()
        });
        generated.set_date(date);
        generated.set_time(time);
        generated.set_font(font);
        for (name, actual, expected) in [
            (
                "text",
                Value::String(generated.get_text()),
                Value::String(format!("key-{id}")),
            ),
            ("chord", generated.get_chord().into(), (id == 19).into()),
            ("delta", generated.get_delta().into(), Length(-2.5).into()),
            ("lines", generated.get_lines().into(), 3.5_f64.into()),
            (
                "button",
                generated.get_button().into(),
                PointerButton::Secondary.into(),
            ),
            ("touch", generated.get_touch().into(), (id == 19).into()),
            ("contact", generated.get_contact().into(), id.into()),
            ("start", generated.get_start().into(), Length(12.0).into()),
            ("year", generated.get_year().into(), 2026_i64.into()),
            ("seconds", generated.get_seconds().into(), id.into()),
            (
                "family",
                generated.get_family().into(),
                "serif".to_owned().into(),
            ),
            ("size", generated.get_size().into(), Length(18.0).into()),
            ("italic", generated.get_italic().into(), true.into()),
        ] {
            assert_eq!(actual, expected, "generated {name}");
            for ui in [&unoptimized, &optimized] {
                assert_eq!(ui.get(name), Ok(expected.clone()), "interpreted {name}");
            }
        }
    }
}

#[test]
fn interpreted_and_generated_counter_match_across_property_and_event_updates() {
    let source = include_str!("../../../../examples/counter/counter.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "counter.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("Counter")
        .unwrap();
    let mut generated = Counter::new();

    assert_same_counter(&interpreted, &generated);
    interpreted.set("count", Value::Int(21)).unwrap();
    generated.set_count(21);
    assert_same_counter(&interpreted, &generated);

    let scene = interpreted.try_render().unwrap();
    assert!(interpreted.dispatch_at(&scene, &[0, 2], "clicked"));
    assert!(generated.dispatch("add", "clicked"));
    assert_same_counter(&interpreted, &generated);
}

#[test]
fn standalone_mlir_validates_declaration_names_before_either_backend() {
    let source = r#"
        export struct DataPoint { weight: int }
        export component Name_Probe inherits Window {
            in-out property <int> first-value: 2;
            in-out property <int> other-value: 7;
            pure callback convert(int) -> int;
            pure callback reset-counter();
            convert(value) => { value + root.first-value }
            display := Text { text <- "Ready"; }
        }
    "#;
    let doc = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&doc, "standalone-names.xr").unwrap();
    let module = xrack_compiler::mlir::Module::parse(&raw).unwrap();
    assert!(xrack_compiler::codegen::generate(&module).is_ok());
    let ui = xrack_interpreter::load_mlir(&raw)
        .unwrap()
        .create("Name_Probe")
        .unwrap();
    assert_eq!(
        ui.invoke("convert", &[3_i64.into()]),
        Ok(Some(5_i64.into()))
    );

    for (before, after, message) in [
        (
            "sym_name = \"Name_Probe\"",
            "sym_name = \"Name Probe\"",
            "invalid declaration name",
        ),
        (
            "sym_name = \"DataPoint\"",
            "sym_name = \"Name-Probe\"",
            "duplicate symbol after normalizing",
        ),
        (
            "name = \"other-value\"",
            "name = \"first_value\"",
            "duplicate member",
        ),
        (
            "name = \"reset-counter\"",
            "name = \"first_value\"",
            "duplicate member",
        ),
        (
            "key = \"display\"",
            "key = \"bad/key\"",
            "invalid element key",
        ),
    ] {
        let text = raw.replace(before, after);
        assert_ne!(text, raw, "fixture did not contain {before}");
        let diagnostic = xrack_compiler::mlir::Module::parse(&text).unwrap_err();
        assert!(diagnostic.contains(message), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&text).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
}

#[test]
fn module_only_backends_validate_and_plan_literal_vector_paths() {
    use xrack_compiler::{codegen, mlir};

    let lower = |commands: &str| {
        let source = format!(
            r#"export component App inherits Window {{
                badge := Path {{ commands <- "{commands}"; }}
            }}"#,
        );
        mlir::lower_module(&xrack_compiler::parse(&source).unwrap(), "vector-path.xr").unwrap()
    };
    for module in [lower("M0 0 L10"), lower("M0 0 L10").optimize().unwrap()] {
        let interpreted = Program::from_module(&module).err().unwrap();
        let Err(compiled) = codegen::generate(&module) else {
            panic!("codegen accepted invalid vector path commands");
        };
        assert!(compiled.contains("vector-path.xr:"));
        assert!(compiled.contains("invalid Path commands"));
        assert_eq!(interpreted, xrack_interpreter::Error::Invalid(compiled));
    }

    let commands = "M0 0 L10 10";
    let raw = lower(commands);
    let optimized = lower(commands).optimize().unwrap();
    for (module, planned) in [(&raw, false), (&optimized, true)] {
        let scene = Program::from_module(module)
            .unwrap()
            .create("App")
            .unwrap()
            .try_render()
            .unwrap();
        let geometry = scene.find("badge").unwrap().vector_path_geometry(commands);
        assert_eq!(geometry.is_some(), planned);
        if let Some((bounds, segments)) = geometry {
            assert_eq!(bounds, [0.0, 0.0, 10.0, 10.0]);
            assert!(!segments.is_empty());
        }
        let rust = codegen::generate(module).unwrap().to_string();
        assert_eq!(rust.contains("set_precompiled_path"), planned);
    }
}

#[test]
fn host_translation_catalogs_are_checked_before_running_either_backend() {
    use std::collections::BTreeMap;
    use xrack_compiler::codegen::{EmbeddedTranslations, generate_with_translations};
    use xrack_runtime::{LocaleContext, TranslationCatalog};

    let source = r#"
        translations "catalog.toml";
        export component App inherits Window {
            title <- @tr("title", count: 3);
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "host-localization.xr").unwrap();
    let generate = |locales| {
        generate_with_translations(
            &module,
            &BTreeMap::new(),
            &[],
            &BTreeMap::new(),
            Some(&EmbeddedTranslations {
                default: "en-US".into(),
                locales,
            }),
        )
    };
    for (english, french, message) in [
        ("other = Missing", "", "has no message value for 'title'"),
        (
            "title = { details }\ndetails = { $other }",
            "",
            "requires argument 'other'",
        ),
        (
            "title = { $count } items",
            "title = { $missing }",
            "requires argument 'missing'",
        ),
    ] {
        let locales = BTreeMap::from([
            ("en-US".into(), english.into()),
            ("fr".into(), french.into()),
        ]);
        let catalog = TranslationCatalog::from_owned("en-US", locales.clone()).unwrap();
        let Err(compiled) = generate(locales) else {
            panic!("codegen accepted invalid translations");
        };
        let interpreted = Program::from_module_with_translations(&module, Some(catalog))
            .err()
            .expect("interpreter accepted invalid translations");
        assert!(
            compiled.contains(message) && compiled.contains("host-localization.xr"),
            "{compiled}"
        );
        assert_eq!(interpreted, xrack_interpreter::Error::Invalid(compiled));
    }

    let locales = BTreeMap::from([
        ("en-US".into(), "title = { $count } items".into()),
        ("fr".into(), "other = Autre".into()),
    ]);
    generate(locales.clone()).unwrap();
    let catalog = TranslationCatalog::from_owned("en-US", locales).unwrap();
    let locale = LocaleContext::default();
    locale.set_locale("fr").unwrap();
    let ui = Program::from_module_with_translations(&module, Some(catalog))
        .unwrap()
        .create_with_locale("App", locale)
        .unwrap();
    let scene = ui.try_render().unwrap();
    assert!(scene.text("title").unwrap().ends_with(" items"));
}

#[test]
fn host_supplied_nine_slice_assets_are_validated_before_instantiation() {
    use std::collections::BTreeMap;
    use xrack_runtime::{ImageAsset, ImageFormat, LoadedAnimation, LoadedImage, NineSlice};

    let source = r#"export component Frame inherits Window {
        Image { source <- @image-url("frame.svg", nine-slice(4)); }
    }"#;
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "host-frame.xr").unwrap();
    let load = |asset: Option<ImageAsset>| {
        Program::from_module_with_assets(
            &module,
            None,
            None,
            asset
                .into_iter()
                .map(|image| ("frame.svg".into(), image))
                .collect(),
        )
    };
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#;
    let image = ImageAsset::Loaded(LoadedImage::new(ImageFormat::Svg, svg.to_vec(), [16, 16]));
    let program = load(Some(image)).unwrap();
    let scene = program.create("Frame").unwrap().try_render().unwrap();
    let image = scene.children[0].image_asset("source").unwrap();
    assert_eq!(image.size(), [16, 16]);
    assert_eq!(
        image.pixels().unwrap().edges,
        Some(NineSlice {
            top: 4,
            right: 4,
            bottom: 4,
            left: 4
        })
    );

    let missing =
        xrack_compiler::codegen::generate_with_images(&module, &BTreeMap::new()).unwrap_err();
    assert_eq!(load(None).err().unwrap().to_string(), missing);
    for (asset, diagnostic) in [
        (
            ImageAsset::Loaded(LoadedImage::new(
                ImageFormat::Svg,
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="16"/>"#.to_vec(),
                [8, 16],
            )),
            "must leave a nonempty center",
        ),
        (
            ImageAsset::Animated(std::rc::Rc::new(LoadedAnimation::new(
                [16, 16],
                vec![(100, vec![])],
                0,
            ))),
            "requires a static PNG or SVG source",
        ),
    ] {
        let error = load(Some(asset))
            .err()
            .expect("asset validation should fail at load time");
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}

#[test]
fn host_images_match_file_decoding_and_validate_animation_frames() {
    use std::collections::BTreeMap;
    use xrack_compiler::codegen::{self, EmbeddedImage};
    use xrack_runtime::ImageFormat;

    let source = r#"export component App inherits Window {
        AnimatedImage { source <- @image-url("asset"); }
    }"#;
    let module =
        xrack_compiler::lower(&xrack_compiler::parse(source).unwrap(), "host-image.xr").unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="20"/>"#;
    let png = std::fs::read("examples/media/assets/landscape.png").unwrap();
    let png_size = [96, 48];
    let generate =
        |image| codegen::generate_with_images(&module, &BTreeMap::from([("asset".into(), image)]));
    let load = |image: EmbeddedImage| {
        Program::from_module_with_assets(
            &module,
            None,
            None,
            BTreeMap::from([("asset".into(), image.into_image_asset())]),
        )
    };
    let vector = |size, bytes: &[u8]| EmbeddedImage::Static {
        format: ImageFormat::Svg,
        size,
        bytes: bytes.to_vec(),
    };
    let animation = |frames| EmbeddedImage::Animated {
        size: png_size,
        frames,
        plays: 1,
    };
    let cases = [
        (
            vector([8, 20], svg),
            vector([8, 20], svg),
            "declared dimensions",
        ),
        (
            vector([16, 20], b"invalid SVG"),
            vector([16, 20], b"invalid SVG"),
            "image \"asset\"",
        ),
        (animation(vec![]), animation(vec![]), "no frames"),
        (
            animation(vec![(100, png.clone()), (100, png.clone())]),
            animation(vec![(100, png.clone()), (100, png.clone())]),
            "frame 2 must end after",
        ),
        (
            animation(vec![(100, Vec::new())]),
            animation(vec![(100, Vec::new())]),
            "frame 1:",
        ),
        (
            EmbeddedImage::Animated {
                size: [8, 8],
                frames: vec![(100, png.clone())],
                plays: 1,
            },
            EmbeddedImage::Animated {
                size: [8, 8],
                frames: vec![(100, png.clone())],
                plays: 1,
            },
            "frame 1: declared dimensions",
        ),
    ];
    for (embedded, loaded, diagnostic) in cases {
        let Err(compiled) = generate(embedded) else {
            panic!("codegen accepted an invalid host image");
        };
        assert!(compiled.contains(diagnostic), "{compiled}");
        assert_eq!(
            load(loaded).err(),
            Some(xrack_interpreter::Error::Invalid(compiled))
        );
    }
    assert!(generate(vector([16, 20], svg)).is_ok());
    let scene = load(vector([16, 20], svg))
        .unwrap()
        .create("App")
        .unwrap()
        .try_render()
        .unwrap();
    assert_eq!(
        scene.children[0].image_asset("source").unwrap().size(),
        [16, 20]
    );
    assert!(generate(animation(vec![(100, png.clone())])).is_ok());
    assert!(load(animation(vec![(100, png)])).is_ok());

    use xrack_runtime::{Image, ImageAnimation, ImageAnimationFrame, ImageAsset};
    static BROKEN_TIMELINE: ImageAnimation = ImageAnimation::new(
        [96, 48],
        &[ImageAnimationFrame {
            end_ms: 0,
            png: &[],
        }],
        1,
    );
    let load_asset = |image: Image| {
        Program::from_module_with_assets(
            &module,
            None,
            None,
            BTreeMap::from([("asset".into(), ImageAsset::Embedded(image))]),
        )
    };
    assert!(load_asset(Image::Empty).is_ok());
    assert_eq!(
        load_asset(Image::Animated(&BROKEN_TIMELINE)).err(),
        Some(xrack_interpreter::Error::Invalid(
            "image \"asset\": frame 1 must end after 0 ms".into(),
        )),
    );
}

#[test]
fn linked_scroll_updates_and_user_notifications_match_compiled_component() {
    use list_ui::LinkedScrollDemo;
    use xrack_layout::{Point, Size};
    use xrack_runtime::Length;

    let source = include_str!("../../../../examples/list/list.xr");
    let module = xrack_compiler::prepare_preview(source, "list.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("LinkedScrollDemo")
        .unwrap();
    let size = Size::new(540.0, 270.0);
    let mut instance = ui_driver::UiDriver::new(instance, FixedText, size);
    let mut generated = ui_driver::UiDriver::new(LinkedScrollDemo::new(), FixedText, size);
    let compare = |instance: &Instance, generated: &LinkedScrollDemo| {
        for (name, expected) in [
            ("large-y", generated.get_large_y().into()),
            ("small-y", generated.get_small_y().into()),
            ("follower-y", generated.get_follower_y().into()),
            ("vertical", generated.get_vertical().into()),
            ("horizontal", generated.get_horizontal().into()),
            ("large-writeback", generated.get_large_writeback().into()),
            ("large-scrolls", Value::Int(generated.get_large_scrolls())),
            ("small-scrolls", Value::Int(generated.get_small_scrolls())),
        ] {
            assert_eq!(instance.get(name), Ok(expected), "{name}");
        }
    };
    compare(instance.component(), generated.component());

    for (point, delta) in [
        (Point { x: 96.0, y: 125.0 }, Point { x: 30.0, y: 20.0 }),
        (Point { x: 414.0, y: 125.0 }, Point { x: 0.0, y: 30.0 }),
    ] {
        assert!(instance.scroll_at(point, delta));
        assert!(generated.scroll_at(point, delta));
        compare(instance.component(), generated.component());
    }
    instance.update(|ui| ui.set("vertical", Length(-170.0).into()).unwrap());
    generated.update(|ui| ui.set_vertical(Length(-170.0)));
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("small-y"),
        Ok(Length(-60.0).into())
    );
    assert_eq!(
        instance.component().get("follower-y"),
        Ok(Length(-170.0).into())
    );

    instance.update(|ui| assert!(ui.dispatch("move-small", "clicked")));
    generated.update(|ui| assert!(ui.dispatch("move-small", "clicked")));
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("vertical"),
        Ok(Length(-40.0).into())
    );
    assert_eq!(instance.component().get("large-scrolls"), Ok(Value::Int(1)));
    assert_eq!(instance.component().get("small-scrolls"), Ok(Value::Int(0)));
}

#[test]
fn instance_state_targets_validate_aliases_the_same_in_both_backends() {
    let source = |binding, overrides| {
        format!(
            r#"
            component StateTarget inherits Rectangle {{
                in-out property <float> level: 2;
                in-out property <float> first <-> root.level;
                in-out property <float> second <-> root.level;
            }}
            export component StateAliasProbe inherits Window {{
                in-out property <bool> active: true;
                in-out property <float> external: 1;
                out property <float> observed <- child.level;
                child := StateTarget {{ {binding} }}
                states [ override when root.active: {{ {overrides} }} ]
            }}
        "#
        )
    };
    let diagnostic = "states target multiple aliases of the same component input at `second`";
    let ambiguous = source("", "child.first: 4; child.second: 5;");
    let inactive = ambiguous.replace("when root.active", "when false");
    for source in [&ambiguous, &inactive] {
        let filename = "state-alias.xr";
        let document = xrack_compiler::parse(source).unwrap();
        let raw = xrack_compiler::mlir::lower(&document, filename).unwrap();
        assert_eq!(raw.matches("\"xr.instance_state\"").count(), 2);
        let compile = xrack_compiler::compile(source, filename).err().unwrap();
        let preview = xrack_compiler::prepare_preview(source, filename, Default::default())
            .err()
            .unwrap();
        let interpreted = xrack_interpreter::load_mlir(&raw).err().unwrap();
        assert!(compile.to_string().contains(diagnostic), "{compile}");
        assert_eq!(preview.to_string(), compile.to_string());
        assert_eq!(interpreted.to_string(), compile.to_string());
    }

    let initialized = source("first: root.external;", "child.second: 4;");
    let initialized =
        xrack_compiler::prepare_preview(&initialized, "state-initial.xr", Default::default())
            .unwrap();
    let initialized = Program::from_module(&initialized.module)
        .unwrap()
        .create("StateAliasProbe")
        .unwrap();
    assert_eq!(initialized.get("observed"), Ok(4.0.into()));
    initialized.set("external", 7.0.into()).unwrap();
    initialized.set("active", false.into()).unwrap();
    assert_eq!(initialized.get("observed"), Ok(1.0.into()));

    let source = source("first <- root.external;", "child.second: 4;");
    xrack_compiler::compile(&source, "state-alias.xr").unwrap();
    let preview =
        xrack_compiler::prepare_preview(&source, "state-alias.xr", Default::default()).unwrap();
    let ui = Program::from_module(&preview.module)
        .unwrap()
        .create("StateAliasProbe")
        .unwrap();
    assert_eq!(ui.get("observed"), Ok(4.0.into()));
    ui.set("active", false.into()).unwrap();
    assert_eq!(ui.get("observed"), Ok(1.0.into()));

    // Feed a verified MLIR link directly to the interpreter, bypassing DSL diagnostics.
    let mlir = preview.module.to_mlir();
    assert_eq!(mlir.matches(r#""xr.bind""#).count(), 1);
    let linked = mlir.replacen(r#""xr.bind""#, r#""xr.instance_link""#, 1);
    let error = xrack_interpreter::load_mlir(&linked)
        .and_then(|program| program.create("StateAliasProbe"))
        .err()
        .expect("state input over a two-way link was accepted");
    assert!(
        error
            .to_string()
            .contains("state cannot override two-way input `second`"),
        "{error}"
    );
}

#[test]
fn instance_callback_handlers_validate_shared_alias_targets() {
    let source = |second_owner: &str, handlers: &str| {
        format!(
            r#"
            component CallbackLeaf inherits Rectangle {{
                callback received(int);
            }}
            component CallbackTarget inherits Rectangle {{
                callback first <-> left.received;
                callback second <-> {second_owner}.received;
                left := CallbackLeaf {{}}
                right := CallbackLeaf {{}}
            }}
            export component CallbackAliasProbe inherits Window {{
                out property <int> observed;
                callback fire();
                fire => {{ child.first(5); child.second(7); }}
                child := CallbackTarget {{ {handlers} }}
            }}
        "#
        )
    };
    let first = "first(value) => { root.observed = root.observed * 10 + value; }";
    let both =
        format!("{first} second(value) => {{ root.observed = root.observed * 10 + value + 1; }}");
    let duplicate = source("left", &both);
    let diagnostic = "multiple instance handlers target the same callback";
    let compiled = xrack_compiler::compile(&duplicate, "callback-alias.xr")
        .err()
        .expect("duplicate instance handlers were accepted by the compiler");
    assert!(compiled.to_string().contains(diagnostic), "{compiled}");
    let document = xrack_compiler::parse(&duplicate).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "callback-alias.xr").unwrap();
    let interpreted = xrack_interpreter::load_mlir(&raw).err().unwrap();
    assert_eq!(interpreted.to_string(), compiled.to_string());

    for (valid, observed) in [(source("left", first), 57), (source("right", &both), 58)] {
        xrack_compiler::compile(&valid, "callback-alias.xr").unwrap();
        let preview =
            xrack_compiler::prepare_preview(&valid, "callback-alias.xr", Default::default())
                .unwrap();
        let ui = Program::from_module(&preview.module)
            .unwrap()
            .create("CallbackAliasProbe")
            .unwrap();
        assert_eq!(ui.invoke("fire", &[]), Ok(None));
        assert_eq!(ui.get("observed"), Ok(Value::Int(observed)));
    }
}

#[test]
fn fixed_split_sizes_follow_declared_slots_and_reject_stale_updates() {
    use split_ui::FillSplitDemo;
    use xrack_layout::{Interaction, NavigationKey, Size};

    let mut actual = interpret_split_fixture("FillSplitDemo");
    let mut expected = FillSplitDemo::new();
    let size = Size::new(680.0, 320.0);
    let wide = Size::new(880.0, 320.0);
    let path = [0, 2];
    fn resize(component: &mut impl Component, size: Size) -> [f32; 3] {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(component, &input, size);
        assert_eq!(split_widths(&layout), [120.0, 356.0, 160.0]);
        let handle = input
            .accessibility_target(&scene, &layout, &[0, 2, 3])
            .unwrap();
        input.focus_target(&scene, &layout, handle);
        let resize = input
            .split_key(&scene, &layout, NavigationKey::Right)
            .unwrap();
        let sizes = resize.sizes.as_ref().unwrap();
        assert_eq!(sizes.as_slice(), &[(0, 128.0), (1, 348.0)]);
        assert!(!component.resize_split_at(&scene, &resize.path, &resize.weights));
        assert!(component.resize_split_sizes_at(&scene, &resize.path, sizes));
        assert!(!component.resize_split_sizes_at(&scene, &resize.path, sizes));
        split_widths(&prepare_list(component, &input, size).1)
    }
    assert_eq!(resize(&mut actual, size), resize(&mut expected, size));
    assert!(actual.dispatch("save", "clicked"));
    assert!(expected.dispatch("save", "clicked"));
    assert_eq!(
        actual.get("saved-layout"),
        Ok(expected.get_saved_layout().into())
    );
    let input = Interaction::default();
    assert_eq!(
        split_widths(&prepare_list(&actual, &input, wide).1),
        [128.0, 548.0, 160.0]
    );
    actual.set("show-editor", false.into()).unwrap();
    expected.set_show_editor(false);
    let (scene, layout) = prepare_list(&actual, &input, size);
    let (_, expected_layout) = prepare_list(&expected, &input, size);
    assert_eq!(split_widths(&layout), split_widths(&expected_layout));
    assert!(!actual.resize_split_sizes_at(&scene, &path, &[(0, 120.0), (1, 348.0)]));
}

#[test]
fn programmatic_toggle_updates_owning_storage_without_user_events_in_both_backends() {
    use controls_ui::ProgrammaticToggleDemo;
    use xrack_runtime::{CheckState, FocusRequests};

    fn exercise<C: Component>(
        mut ui: C,
        toggle: impl Fn(&mut C),
        pinned: impl Fn(&C) -> bool,
        user_events: impl Fn(&C) -> i64,
        hide_pin: impl Fn(&mut C),
        read_checked: impl Fn(&C) -> [bool; 6],
        show_grid_alias: impl Fn(&mut C),
    ) {
        let effects = FocusRequests::default();
        let _focus = effects.enter();
        let initial = ui.render_shared();
        assert!(initial.find("comfy").unwrap().boolean("checked", false));
        assert!(!initial.find("unnamed").unwrap().boolean("checked", true));
        for expected in [true, false] {
            toggle(&mut ui);
            // The model state can be observed in the same turn, before drawing.
            assert_eq!(read_checked(&ui), [expected; 6]);
            let scene = ui.render_shared();
            assert_eq!(
                scene.find("mirror-label").unwrap().text("text"),
                Some(if expected {
                    "Shared selection"
                } else {
                    "Not shared"
                }),
            );
            for id in [
                "pin",
                "plain",
                "shared-button",
                "shared-mirror",
                "grouped-flag",
                "compact",
                "grid-choice",
                "filtered",
            ] {
                assert_eq!(
                    scene.find(id).unwrap().boolean("checked", !expected),
                    expected,
                    "{id}"
                );
            }
            assert_eq!(
                scene.find("flag-summary").unwrap().check_state(),
                if expected {
                    CheckState::Checked
                } else {
                    CheckState::Unchecked
                }
            );
            assert!(!scene.find("comfy").unwrap().boolean("checked", true));
            assert!(!scene.find("unnamed").unwrap().boolean("checked", true));
            assert_eq!(pinned(&ui), expected);
            assert_eq!(user_events(&ui), 0);
            assert!(effects.drain().is_empty());
        }
        hide_pin(&mut ui);
        toggle(&mut ui);
        assert!(pinned(&ui));
        assert_eq!(read_checked(&ui), [true; 6]);
        show_grid_alias(&mut ui);
        assert_eq!(read_checked(&ui), [true, true, true, true, false, true]);
        let scene = ui.render_shared();
        assert!(scene.find("grid-alias").unwrap().boolean("checked", false));
        assert!(!scene.find("grid-choice").unwrap().boolean("checked", true));
        assert_eq!(user_events(&ui), 0);
        assert!(ui.dispatch("plain", "clicked"));
        assert_eq!(user_events(&ui), 1);
        assert!(
            ui.render_shared()
                .find("plain")
                .unwrap()
                .boolean("checked", false)
        );
    }

    exercise(
        ProgrammaticToggleDemo::new(),
        ProgrammaticToggleDemo::invoke_toggle_all,
        ProgrammaticToggleDemo::get_pinned,
        ProgrammaticToggleDemo::get_user_events,
        |ui| {
            ui.set_pin_enabled(false);
            ui.set_pin_visible(false);
        },
        |ui| {
            [
                ui.get_plain_checked(),
                ui.get_shared_mirror_checked(),
                ui.get_grouped_flag_checked(),
                ui.get_compact_checked(),
                ui.get_grid_checked(),
                ui.get_filtered_checked(),
            ]
        },
        |ui| ui.set_prefer_grid_alias(true),
    );
    exercise(
        interpret_controls_fixture("ProgrammaticToggleDemo"),
        |ui| {
            ui.invoke("toggle-all", &[]).unwrap();
        },
        |ui| ui.get("pinned") == Ok(true.into()),
        |ui| {
            let Value::Int(count) = ui.get("user-events").unwrap() else {
                unreachable!()
            };
            count
        },
        |ui| {
            ui.set("pin-enabled", false.into()).unwrap();
            ui.set("pin-visible", false.into()).unwrap();
        },
        |ui| {
            [
                "plain-checked",
                "shared-mirror-checked",
                "grouped-flag-checked",
                "compact-checked",
                "grid-checked",
                "filtered-checked",
            ]
            .map(|name| match ui.get(name).unwrap() {
                Value::Bool(checked) => checked,
                other => panic!("expected a bool from {name}, got {other:?}"),
            })
        },
        |ui| ui.set("prefer-grid-alias", true.into()).unwrap(),
    );
}

#[test]
fn calendar_rejects_a_selection_from_before_its_bounds_or_date_changed() {
    use controls_ui::CalendarDemo;
    use xrack_runtime::{CalendarAction, ControlAction, Date};

    let mut interpreted = interpret_controls_fixture("CalendarDemo");
    let mut generated = CalendarDemo::new();
    let calendar = [1];
    let date = Date::new(2024, 4, 10).unwrap();
    let select = ControlAction::Calendar(CalendarAction::Select(date));
    let initial = interpreted.render_shared();
    let compiled_initial = generated.render_shared();

    let limit = Date::new(2024, 3, 1).unwrap();
    interpreted.set("latest", limit.into()).unwrap();
    generated.set_latest(limit);
    let actual = interpreted.control_at(&initial, &calendar, select);
    let compiled = generated.control_at(&compiled_initial, &calendar, select);
    assert_eq!([actual, compiled], [false, false]);
    let original = Date::new(2024, 2, 28).unwrap();
    assert_eq!(interpreted.get("selected"), Ok(original.into()));
    assert_eq!(generated.get_selected(), original);

    interpreted.set("latest", Date::MAX.into()).unwrap();
    generated.set_latest(Date::MAX);
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let scene = ui.render_shared();
        assert!(ui.control_at(&scene, &calendar, select));
        assert!(!ui.control_at(&scene, &calendar, select));
    }
    assert_eq!(interpreted.get("selected"), Ok(date.into()));
    assert_eq!(generated.get_selected(), date);
    assert_eq!(interpreted.get("date-changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_date_changes(), 1);
    assert_eq!(interpreted.get("month-changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_month_changes(), 1);
    assert_same_scene(&interpreted.render(), &generated.render());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn nested_month_grid_checks_live_input_without_rendering_its_siblings() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{CalendarAction, ControlAction, Date};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("NestedMonthGridParity")
        .unwrap();
    let mut generated = expressions_ui::NestedMonthGridParity::new();
    let actual_calls = Rc::new(Cell::new(0));
    let expected_calls = Rc::new(Cell::new(0));
    interpreted
        .on("sibling", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(revision)] = args else {
                    unreachable!()
                };
                calls.set(calls.get() + 1);
                Ok(Some(Value::String(revision.to_string())))
            })
        })
        .unwrap();
    generated.on_sibling({
        let calls = expected_calls.clone();
        move |revision| {
            calls.set(calls.get() + 1);
            revision.to_string()
        }
    });

    let actual = interpreted.render_shared();
    let expected = generated.render_shared();
    let path = [0, 0];
    interpreted.set("revision", 1_i64.into()).unwrap();
    generated.set_revision(1);
    let date = Date::new(2026, 3, 17).unwrap();
    let select = ControlAction::Calendar(CalendarAction::Select(date));
    assert!(interpreted.control_at(&actual, &path, select));
    assert!(generated.control_at(&expected, &path, select));
    assert_eq!(
        interpreted.get("events"),
        Ok(Value::String("D17@3;M3@17;".into()))
    );
    assert_eq!(generated.get_events(), "D17@3;M3@17;");
    assert_eq!((actual_calls.get(), expected_calls.get()), (1, 1));

    let actual = interpreted.render_shared();
    let expected = generated.render_shared();
    assert_eq!((actual_calls.get(), expected_calls.get()), (2, 2));
    let activate = ControlAction::Calendar(CalendarAction::Activate(date));
    assert!(interpreted.control_at(&actual, &path, activate));
    assert!(generated.control_at(&expected, &path, activate));
    assert_eq!(
        interpreted.get("events"),
        Ok(Value::String("D17@3;M3@17;A17;".into()))
    );
    assert_eq!(generated.get_events(), "D17@3;M3@17;A17;");

    interpreted.set("week-start", 7_i64.into()).unwrap();
    generated.set_week_start(7);
    assert!(!interpreted.control_at(&actual, &path, activate));
    assert!(!generated.control_at(&expected, &path, activate));
    assert_eq!((actual_calls.get(), expected_calls.get()), (2, 2));

    interpreted.set("week-start", 1_i64.into()).unwrap();
    generated.set_week_start(1);
    let april = Date::new(2026, 4, 1).unwrap();
    interpreted.set("month", april.into()).unwrap();
    generated.set_month(april);
    assert!(!interpreted.control_at(&actual, &path, activate));
    assert!(!generated.control_at(&expected, &path, activate));
    assert_same_scene(&interpreted.render(), &generated.render());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn month_grid_retains_visible_adjacent_dates_and_renders_day_cell_bindings() {
    use controls_ui::{CalendarAgendaDemo, MonthGridDemo};
    use xrack_runtime::{CalendarAction, CalendarState, ControlAction, Date};

    let mut actual = interpret_controls_fixture("MonthGridDemo");
    let mut expected = MonthGridDemo::new();
    let path = [6];
    let adjacent = Date::new(2020, 12, 28).unwrap();
    let select = ControlAction::Calendar(CalendarAction::Select(adjacent));
    assert!(actual.control_at(&actual.render(), &path, select));
    assert!(expected.control_at(&expected.render(), &path, select));
    assert_eq!(
        actual.get("month").unwrap(),
        Value::Date(Date::new(2021, 1, 1).unwrap())
    );
    let stale = actual.render();
    let expected_stale = expected.render();
    let activate = ControlAction::Calendar(CalendarAction::Activate(adjacent));
    assert!(actual.control_at(&stale, &path, activate));
    assert!(expected.control_at(&expected_stale, &path, activate));
    actual.set("sunday", false.into()).unwrap();
    expected.set_sunday(false);
    assert!(!actual.control_at(&stale, &path, activate));
    assert!(!expected.control_at(&expected_stale, &path, activate));
    let browse = ControlAction::Calendar(CalendarAction::Browse(Date::new(2021, 3, 1).unwrap()));
    assert!(actual.control_at(&actual.render(), &path, browse));
    assert!(expected.control_at(&expected.render(), &path, browse));
    assert_eq!(actual.get("activations").unwrap(), Value::Int(1));
    assert_eq!(actual.get("browses").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());

    let mut actual = interpret_controls_fixture("CalendarAgendaDemo");
    let mut expected = CalendarAgendaDemo::new();
    let review = Date::new(2026, 11, 12).unwrap();
    let review_description = |ui: &dyn Component| {
        let scene = ui.render();
        let grid = scene.at_path(&path).unwrap();
        let index = CalendarState::from_node(grid)
            .cells(1)
            .iter()
            .position(|date| *date == Some(review))
            .unwrap();
        let cells = grid.calendar_cells().unwrap();
        assert_eq!(cells.len(), 42);
        cells[index]
            .text("accessible-description")
            .unwrap()
            .to_owned()
    };
    assert_eq!(review_description(&actual), "Review");
    actual
        .set("review-label", Value::String("更新的评审".into()))
        .unwrap();
    expected.set_review_label("更新的评审".into());
    let action = ControlAction::Calendar(CalendarAction::Activate(review));
    assert!(actual.control_at(&actual.render(), &path, action));
    assert!(expected.control_at(&expected.render(), &path, action));
    assert_eq!(review_description(&actual), "更新的评审");
    assert_eq!(actual.get("selected").unwrap(), Value::Date(review));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn check_group_bulk_updates_include_hidden_members_without_child_events() {
    use controls_ui::CheckGroupDemo;
    use xrack_runtime::CheckState;

    let mut actual = interpret_controls_fixture("CheckGroupDemo");
    let mut expected = CheckGroupDemo::new();
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(
        actual.get("summary").unwrap(),
        Value::CheckState(CheckState::PartiallyChecked)
    );
    actual.set("show-validation", false.into()).unwrap();
    expected.set_show_validation(false);

    for state in [CheckState::Checked, CheckState::PartiallyChecked] {
        actual
            .invoke("apply-all", &[Value::CheckState(state)])
            .unwrap();
        expected.invoke_apply_all(state);
        assert_eq!(
            actual.get("summary").unwrap(),
            Value::CheckState(CheckState::Checked)
        );
        assert_same_scene(&actual.render(), &expected.render());
    }
    for name in ["assets", "metadata", "background-work"] {
        assert_eq!(actual.get(name).unwrap(), Value::Bool(true));
    }
    assert_eq!(
        actual.get("validation").unwrap(),
        Value::CheckState(CheckState::Checked)
    );
    assert_eq!(actual.get("child-edits").unwrap(), Value::Int(0));

    assert!(actual.dispatch_at(&actual.render(), &[0, 1], "clicked"));
    assert!(expected.dispatch_at(&expected.render(), &[0, 1], "clicked"));
    assert_eq!(
        actual.get("master-result").unwrap(),
        Value::CheckState(CheckState::Unchecked)
    );
    actual.set("group-enabled", false.into()).unwrap();
    expected.set_group_enabled(false);
    let scene = actual.render();
    let member = scene
        .at_path(&[0, 2, 0, 0])
        .unwrap()
        .button_view()
        .group
        .as_ref()
        .unwrap();
    assert!(!member.group.exclusive && !member.group.enabled);
    assert_eq!(member.group.paths().len(), 4);
    assert!(!actual.dispatch_at(&scene, &[0, 2, 0, 0], "clicked"));
    assert_same_scene(&scene, &expected.render());
    assert_eq!(actual.take_error(), None);
}
