use super::*;
const CHARACTER: &str = include_str!("../samples/character.xr");

#[test]
fn a_script_drives_the_character_and_observes_a_ground_jump_air_jump_and_landing()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::{CharacterMotor, MotorOptions};
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [18 * 16, 12 * 16])?;
    let logic = studio::logic::ActorSource {
        source: CHARACTER.into(),
        ..Default::default()
    };
    let motor = CharacterMotor {
        options: MotorOptions {
            air_jumps: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    map.set_components(
        id,
        [
            ("CharacterMotor".into(), Inspection::collect(&motor).stored),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&logic).stored),
        ]
        .into(),
    )?;
    let mut s = profile.start(&map, Default::default())?;
    let state = |s: &Session| {
        let w = &s.runtime.app.world;
        let e = s.entity(id).unwrap();
        let style = w.get::<Appearance>(e).unwrap();
        let state = w.get::<CharacterMotor>(e).unwrap().status.unwrap().state;
        (style.scale, style.yaw, state.jumps, state.grounded)
    };
    for _ in 0..10 {
        s.step()?;
    }
    assert_eq!(state(&s), (100, 0, 0, true));
    assert!(s.input_key("d", true));
    assert!(s.input_key(" ", true));
    s.step()?;
    s.step()?;
    assert_eq!(state(&s), (115, 0, 1, false));
    assert!(s.position(id).unwrap()[0] > 0.09);
    s.input_key(" ", false);
    s.step()?;
    s.input_key(" ", true);
    s.step()?;
    s.step()?;
    assert_eq!(state(&s), (115, 90, 2, false));
    s.input_key(" ", false);
    s.input_key("d", false);
    s.step()?;
    let mut other = s.fork(&map)?;
    for _ in 0..78 {
        s.step()?;
        other.step()?;
        assert_eq!(state(&s), state(&other));
    }
    assert_eq!(state(&s), (100, 90, 2, true));
    Ok(())
}

#[test]
fn jumping_has_identical_call_arguments_in_native_and_interpreted_actors()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Vector3D;
    let doc = studio::logic::source::Projection::parse(CHARACTER)?;
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(&doc, &profile)?;
    let ast = xrack_compiler::parse_document(CHARACTER, "character.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "character.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = character_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let axis = Vector3D::new(0.6, 0., -0.8);
    native.on_input_movement(move || axis);
    native.on_is_on_floor(|| true);
    let q = a.clone();
    native.on_set_velocity(move |v| q.borrow_mut().push(Value::Vector3D(v)));
    let q = a.clone();
    native.on_request_jump(move |v| q.borrow_mut().push(Value::Float(v)));
    let q = a.clone();
    native.on_release_jump(move |v| q.borrow_mut().push(Value::Float(v)));
    let q = a.clone();
    native.on_turn_by(move |v| {
        q.borrow_mut().push(Value::Int(v));
        v
    });
    let q = a.clone();
    native.on_resize(move |v| q.borrow_mut().push(Value::Int(v)));
    live.on_mut("input-movement", move |_| Ok(Some(Value::Vector3D(axis))))?;
    live.on_mut("is-on-floor", |_| Ok(Some(Value::Bool(true))))?;
    for callback in [
        "set-velocity",
        "request-jump",
        "release-jump",
        "turn-by",
        "resize",
    ] {
        let q = b.clone();
        live.on_mut(callback, move |args| {
            q.borrow_mut().push(args[0].clone());
            Ok((callback == "turn-by").then(|| args[0].clone()))
        })?;
    }
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    for pressed in [true, false] {
        native.emit_action_changed("interact".into(), pressed);
        live.emit_signal(
            "action-changed",
            &[Value::String("interact".into()), Value::Bool(pressed)],
        )?;
    }
    native.emit_jumped("air".into(), 2);
    live.emit_signal("jumped", &[Value::String("air".into()), Value::Int(2)])?;
    native.emit_landed(3., 1);
    live.emit_signal("landed", &[Value::Float(3.), Value::Int(1)])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            Value::Vector3D(Vector3D::new(3., 0., -4.)),
            Value::Float(5.2),
            Value::Float(0.5),
            Value::Int(90),
            Value::Int(115),
            Value::Int(100)
        ]
    );
    Ok(())
}

#[test]
fn character_sheet_configures_a_live_motor_and_preserves_jump_binding_on_rename()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::Studio;
    use xrack_game::{activity::CharacterController3D, physics::CharacterMotor};
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("jumps");
    super::projects::create(&root, "empty")?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [18 * 16, 12 * 16])?;
    let path = root.join("scene.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let (app, guard) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let command = |ui: &mut UiDriver<Studio>, name: &str, k| {
        ui.update(|s| s.invoke_data_action(name.into(), k, String::new()));
        assert!(
            !ui.component().get_failed(),
            "{name} · {}",
            ui.component().get_notice()
        );
    };
    ui.click("open-data");
    ui.click("data-character");
    assert!(
        ui.component().get_motor_open(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_motor_form().attached);
    ui.click("motor-control");
    let view = ui.component().get_motor_form();
    assert!(
        view.attached && view.controlled,
        "{}",
        ui.component().get_notice()
    );
    assert!(view.held_height > view.tap_height && view.tap_height > 0);
    assert!(view.held_ms > view.tap_ms && view.tap_ms > 0);
    assert!(view.full.starts_with('M') && view.tap.starts_with('M'));
    command(&mut ui, "motor-jump", 700);
    let higher = ui.component().get_motor_form();
    assert!(higher.held_height > view.held_height && higher.held_ms > view.held_ms);
    ui.click("motor-undo");
    assert_eq!(
        ui.component().get_motor_form().held_height,
        view.held_height
    );
    ui.click("motor-redo");
    assert_eq!(
        ui.component().get_motor_form().held_height,
        higher.held_height
    );
    ui.click("motor-body");
    command(&mut ui, "motor-slope", 42);
    command(&mut ui, "motor-snap", 14);
    ui.click("motor-inherit");
    ui.click("motor-reports");
    ui.update(|s| s.invoke_data_action("motor-slope".into(), 90, String::new()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_motor_form().slope, 42);
    ui.click("motor-air");
    command(&mut ui, "motor-extra", 1);
    command(&mut ui, "motor-slide", 200);
    command(&mut ui, "motor-push", 300);
    ui.click("motor-back");
    ui.click("data-inputs");
    command(&mut ui, "input-pick", 4);
    ui.update(|s| s.set_input_name("leap".into()));
    ui.click("action-rename");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("action-back");
    ui.click("data-character");
    assert_eq!(ui.component().get_motor_form().jump_action, "leap");
    ui.click("motor-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(!ui.component().get_dirty());
    drop((ui, guard));
    let map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let m = studio::play::read::<CharacterMotor>(&map, actor, "CharacterMotor").unwrap();
    let drive =
        studio::play::read::<CharacterController3D>(&map, actor, "CharacterController3D").unwrap();
    assert!(m.options.inherit_platform_velocity && m.options.report_hits);
    assert_eq!(m.options.max_slope, Some(42.));
    assert_eq!(m.options.snap_distance, Some(0.14));
    assert_eq!(m.options.air_jumps, 1);
    assert_eq!(drive.jump_action, "leap");
    let (play, _scope) = studio::open_project(&root, true)?;
    assert!(play.get_jump_control());
    assert!(play.get_control_guide().contains("Jump"));
    let mut session = studio::GameProfile::new()?.start(&map, Default::default())?;
    for _ in 0..5 {
        session.step()?;
    }
    let y = session.position(actor).unwrap()[1];
    assert!(session.input_action("leap", true));
    let mut peak = 0f64;
    for _ in 0..90 {
        session.step()?;
        peak = peak.max(session.position(actor).unwrap()[1] - y);
    }
    assert!((peak * 100. - higher.held_height as f64).abs() < 2.);
    Ok(())
}

#[test]
fn motor_sheet_uses_the_same_controls_and_localization_in_aot_and_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::{CharacterForm, Studio};
    use xrack_runtime::{Component, LocaleContext, RecordValue};
    use xrack_testing::{Size, UiDriver};
    let path = "crates/xrack-game-editor/ui/studio.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../../crates/xrack-game-editor/ui/studio.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let live = program.create("Studio")?;
    let mut native = Studio::new();
    let locale = LocaleContext::default();
    native.set_locale_context(locale.clone());
    live.set_locale_context(locale.clone());
    native.set_tuning_open(true);
    native.set_motor_open(true);
    native.set_jump_control(true);
    native.set_interact_key("Space".into());
    live.set("tuning-open", Value::Bool(true))?;
    live.set("motor-open", Value::Bool(true))?;
    live.set("jump-control", Value::Bool(true))?;
    live.set("interact-key", Value::String("Space".into()))?;
    let Value::Record(data) = live.get("motor-form")? else {
        panic!("Missing character form");
    };
    let mut fields = data
        .fields()
        .map(|(name, value)| (name.to_owned(), value.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.insert("attached".into(), Value::Bool(true));
    fields.insert("tab".into(), Value::Int(1));
    live.set(
        "motor-form",
        Value::Record(RecordValue::new("CharacterForm", fields.clone())),
    )?;
    native.set_motor_form(CharacterForm {
        attached: true,
        tab: 1,
        ..Default::default()
    });
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    let _one = native
        .tune()
        .connect(move |args| out.borrow_mut().push(args.clone()));
    let out = b.clone();
    let _two = live.connect("tune", move |args| {
        if let [Value::String(name), Value::Int(i), Value::String(value)] = args {
            out.borrow_mut().push((name.clone(), *i, value.clone()));
        }
    })?;
    let size = Size::new(1200., 740.);
    let mut x = UiDriver::headless(native, size);
    let mut y = UiDriver::headless(live, size);
    for tag in ["en-US", "zh-CN"] {
        locale.set_locale(tag)?;
        x.update(|_| {});
        y.update(|_| {});
        let terms = std::fs::read_to_string(format!("crates/xrack-game-editor/ui/i18n/{tag}.ftl"))?;
        let title = terms
            .lines()
            .find_map(|s| s.strip_prefix("motor-title = "))
            .unwrap();
        assert_eq!(x.node("motor-title").text("text"), Some(title));
        assert_eq!(y.node("motor-title").text("text"), Some(title));
        assert_eq!(
            Value::String(x.component().get_control_guide()),
            y.component().get("control-guide")?
        );
        for id in [
            "motor-reports",
            "motor-inherit",
            "motor-support",
            "motor-air",
            "motor-control",
        ] {
            x.click(id);
            y.click(id);
        }
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(a.borrow().len(), 10);
    fields.insert("side".into(), Value::Bool(true));
    for lift in [false, true] {
        fields.insert("lift".into(), Value::Bool(lift));
        fields.insert("attached".into(), Value::Bool(!lift));
        y.component().set(
            "motor-form",
            Value::Record(RecordValue::new("CharacterForm", fields.clone())),
        )?;
        x.update(|w| {
            w.set_motor_form(CharacterForm {
                side: true,
                lift,
                attached: !lift,
                tab: 1,
                ..Default::default()
            })
        });
        for tag in ["en-US", "zh-CN"] {
            locale.set_locale(tag)?;
            x.update(|_| {});
            y.update(|_| {});
            let messages =
                std::fs::read_to_string(format!("crates/xrack-game-editor/ui/i18n/{tag}.ftl"))?;
            let title = messages
                .lines()
                .find_map(|s| s.strip_prefix("platform-title = "))
                .unwrap();
            assert_eq!(x.node("motor-title").text("text"), Some(title));
            assert_eq!(y.node("motor-title").text("text"), Some(title));
            let controls: &[(_, _)] = if lift {
                &[("lift-on", "lift-power"), ("remove-lift", "lift")]
            } else {
                &[
                    ("platform-face", "face"),
                    ("platform-inherit", "inherit"),
                    ("platform-respawn", "respawn"),
                    ("motor-dim", "dimension"),
                ]
            };
            for &(id, verb) in controls {
                x.click(id);
                y.click(id);
                assert_eq!(
                    a.borrow().last(),
                    Some(&(format!("motor-{verb}"), 0, String::new()))
                );
                assert_eq!(*a.borrow(), *b.borrow());
            }
        }
    }
    assert_eq!(a.borrow().len(), 22);
    Ok(())
}
