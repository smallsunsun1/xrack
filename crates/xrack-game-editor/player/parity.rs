use player_ui::StudioPlayer;
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::{Component, ComponentExt, Value};
use xrack_testing::{Size, UiDriver};

fn field_contact<C: Component>(
    ui: &mut UiDriver<C>,
    touch: bool,
    cancel: bool,
) -> Result<(), String> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    let b = ui.bounds("field");
    for phase in [
        ContactPhase::Down,
        if cancel {
            ContactPhase::Cancel
        } else {
            ContactPhase::Up
        },
    ] {
        ui.dispatch_pointer_event(PointerStep {
            device: if touch {
                PointerDevice::Touch
            } else {
                PointerDevice::Mouse
            },
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at: [b.x + b.width * 0.5, b.y + b.height * 0.5],
        })?;
    }
    Ok(())
}
fn exercise<C: Component>(
    game: C,
    paused: impl Fn(&C) -> bool,
    aim: impl Fn(&C),
) -> Result<(), String> {
    let mut ui = UiDriver::headless(game, Size::new(390., 844.));
    assert!(!paused(ui.component()));
    field_contact(&mut ui, true, false)?;
    aim(ui.component());
    ui.click("pause-button");
    assert!(paused(ui.component()));
    assert!(ui.try_click("cast-button").is_err());
    let _ = ui.try_click("field");
    assert!(ui.try_click("next-button").is_err());
    ui.click("save-button");
    ui.resize(Size::new(852., 393.));
    ui.click("pause-button");
    assert!(!paused(ui.component()));
    ui.click("cast-button");
    let key = xrack_runtime::KeyEvent {
        key: "2".into(),
        ..Default::default()
    };
    assert_eq!(
        ui.dispatch_focus_key(&key, true),
        xrack_runtime::EventResult::Accept
    );
    let b = ui.bounds("skills");
    for phase in [
        xrack_testing::ContactPhase::Down,
        xrack_testing::ContactPhase::Up,
    ] {
        ui.dispatch_pointer_event(xrack_testing::PointerStep {
            device: xrack_testing::PointerDevice::Touch,
            contact: 2,
            button: xrack_testing::ContactButton::Primary,
            phase,
            at: [b.x + b.width * 0.375, b.y + 20.],
        })?;
    }
    ui.click("next-button");
    field_contact(&mut ui, true, false)?;
    aim(ui.component());
    Ok(())
}

#[test]
fn touch_lifecycle_matches_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    let mut native = StudioPlayer::new();
    native.set_multiple(true);
    native.set_has_skill(true);
    native.set_skill_labels(vec!["slash".into(), "bash".into()]);
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let mut preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        entry,
        translations,
    )?;
    let live = program.create("StudioPlayer")?;
    live.set("multiple", Value::Bool(true))?;
    live.set("has-skill", Value::Bool(true))?;
    live.set(
        "skill-labels",
        Value::StringList(vec!["slash".into(), "bash".into()].into()),
    )?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let output = a.clone();
    let _a = native.command().connect(move |(verb, x, z)| {
        if verb != "frame" {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    let output = b.clone();
    let _b = live.signal("command")?.connect(move |args| {
        if let [Value::String(verb), Value::Float(x), Value::Float(z)] = args.as_slice()
            && verb != "frame"
        {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    exercise(native, StudioPlayer::get_paused, |game| {
        game.as_weak()
            .upgrade()
            .unwrap()
            .invoke_move_on_map(0.6, 0.5);
    })?;
    exercise(
        live,
        |game| matches!(game.get("paused"), Ok(Value::Bool(true))),
        |game| {
            game.invoke("move-on-map", &[Value::Float(0.6), Value::Float(0.5)])
                .unwrap();
        },
    )?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        a.borrow().iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        [
            "move",
            "move",
            "pause",
            "save",
            "resume",
            "cast",
            "cast-slot",
            "cast-slot",
            "next",
            "move",
            "move"
        ]
    );
    let events = a.borrow();
    assert!(events[1].1.abs() < 1e-6 && events[1].2 < 0.);
    assert_eq!((events[6].1, events[7].1), (1., 1.));
    assert!(events[10].1 > 0. && events[10].2.abs() < 1e-6);
    Ok(())
}

#[test]
fn dialogue_preserves_the_actor_and_prompt_on_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let mut preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        entry,
        translations,
    )?;
    let live = program.create("StudioPlayer")?;
    let mut native = StudioPlayer::new();
    native.set_dialogue_id(42);
    native.set_dialogue_beat(7);
    native.set_dialogue_text("Choose a direction".into());
    native.set_dialogue_yes("Left".into());
    native.set_dialogue_no("Right".into());
    for (k, v) in [
        ("dialogue-id", Value::Int(42)),
        ("dialogue-beat", Value::Int(7)),
        ("dialogue-text", Value::String("Choose a direction".into())),
        ("dialogue-yes", Value::String("Left".into())),
        ("dialogue-no", Value::String("Right".into())),
    ] {
        live.set(k, v)?;
    }
    let a = Rc::new(RefCell::new(vec![]));
    let out = a.clone();
    let _a = native.command().connect(move |(verb, x, z)| {
        if verb.starts_with("choice-") {
            out.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    let b = Rc::new(RefCell::new(vec![]));
    let out = b.clone();
    let _b = live.signal("command")?.connect(move |args| {
        if let [Value::String(verb), Value::Float(x), Value::Float(z)] = args.as_slice()
            && verb.starts_with("choice-")
        {
            out.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    let size = Size::new(390., 844.);
    let mut x = UiDriver::headless(native, size);
    let mut y = UiDriver::headless(live, size);
    for button in ["dialogue-accept", "dialogue-decline"] {
        x.click(button);
        y.click(button);
    }
    assert_eq!(
        *a.borrow(),
        [
            ("choice-yes".into(), 42., 7.),
            ("choice-no".into(), 42., 7.)
        ]
    );
    assert_eq!(*a.borrow(), *b.borrow());
    Ok(())
}

#[test]
fn portrait_and_landscape_use_the_same_letterboxed_tile_projection()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Image, ItemKind, LoadedImage, Node, RecordList, RecordValue};
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let mut preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        entry,
        translations,
    )?;
    let live = program.create("StudioPlayer")?;
    let mut native = StudioPlayer::new();
    native.set_multiple(true);
    live.set("multiple", Value::Bool(true))?;
    let pixels = Image::Loaded(LoadedImage::from_rgba8([4, 2], vec![250; 32]).unwrap());
    let sheet = player_ui::AtlasSheet {
        pixels: pixels.clone(),
        columns: 2,
        rows: 1,
        inner_w: 4,
        inner_h: 2,
        ..Default::default()
    };
    let live_sheet = Value::Record(RecordValue::new(
        "AtlasSheet",
        [
            ("pixels".into(), Value::Image(pixels)),
            ("columns".into(), Value::Int(2)),
            ("rows".into(), Value::Int(1)),
            ("margin".into(), Value::Int(0)),
            ("gap".into(), Value::Int(0)),
            ("inner-w".into(), Value::Int(4)),
            ("inner-h".into(), Value::Int(2)),
        ]
        .into(),
    ));
    native.set_flat_map(true);
    native.set_follow_actor(true);
    native.set_floor_sheet(sheet.clone());
    native.set_tile_columns(2);
    native.set_tile_rows(1);
    native.set_floor_cells(vec![0, 1]);
    for (above, bits) in [(false, 6), (true, 5)] {
        let name = if above { "canopy" } else { "tracks" };
        let plane = player_ui::ArtLayer {
            name: name.into(),
            sheet: sheet.clone(),
            alpha: 0.75,
            cells: vec![1, -1].into(),
            transforms: vec![bits, 0].into(),
        };
        if above {
            native.set_over_art(vec![plane]);
        } else {
            native.set_under_art(vec![plane]);
        }
        let data = RecordValue::new(
            "ArtLayer",
            [
                ("name".into(), Value::String(name.into())),
                ("sheet".into(), live_sheet.clone()),
                ("alpha".into(), Value::Float(0.75)),
                ("cells".into(), Value::IntList(vec![1, -1])),
                ("transforms".into(), Value::IntList(vec![bits, 0])),
            ]
            .into(),
        );
        live.set(
            if above { "over-art" } else { "under-art" },
            Value::RecordList(RecordList::new("ArtLayer", vec![data])),
        )?;
    }
    native.set_stamps(vec![player_ui::ActorStamp {
        actor: 1,
        frame: 1,
        sheet,
        w: 2.,
        h: 2.,
        anchor: 0.5,
        angle: -35.,
        mirror: true,
        ..Default::default()
    }]);
    for (key, value) in [
        ("flat-map", Value::Bool(true)),
        ("follow-actor", Value::Bool(true)),
        ("floor-sheet", live_sheet.clone()),
        ("tile-columns", Value::Int(2)),
        ("tile-rows", Value::Int(1)),
        ("floor-cells", Value::IntList(vec![0, 1])),
        (
            "stamps",
            Value::RecordList(RecordList::new(
                "ActorStamp",
                vec![RecordValue::new(
                    "ActorStamp",
                    [
                        ("actor".into(), Value::Int(1)),
                        ("frame".into(), Value::Int(1)),
                        ("sheet".into(), live_sheet),
                        ("x".into(), Value::Float(0.)),
                        ("z".into(), Value::Float(0.)),
                        ("w".into(), Value::Float(2.)),
                        ("h".into(), Value::Float(2.)),
                        ("anchor".into(), Value::Float(0.5)),
                        ("angle".into(), Value::Float(-35.)),
                        ("mirror".into(), Value::Bool(true)),
                        ("selected".into(), Value::Bool(false)),
                        ("tint".into(), Value::Color(Color(0))),
                    ]
                    .into(),
                )],
            )),
        ),
    ] {
        live.set(key, value)?;
    }
    let a = Rc::new(RefCell::new(vec![]));
    let b = Rc::new(RefCell::new(vec![]));
    let output = a.clone();
    let _a = native.command().connect(move |(verb, x, z)| {
        if verb != "frame" {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    let output = b.clone();
    let _b = live.signal("command")?.connect(move |args| {
        if let [Value::String(verb), Value::Float(x), Value::Float(z)] = args.as_slice()
            && verb != "frame"
        {
            output.borrow_mut().push((verb.clone(), *x, *z));
        }
    });
    fn find(n: &Node, kind: ItemKind) -> Option<&Node> {
        if n.kind == kind {
            return Some(n);
        }
        n.children.iter().find_map(|n| find(n, kind))
    }
    let size = Size::new(390., 844.);
    let mut x = UiDriver::headless(native, size);
    let mut y = UiDriver::headless(live, size);
    let locale = xrack_runtime::LocaleContext::default();
    assert!(x.find_path("cast-button").is_err() && y.find_path("cast-button").is_err());
    let width = x.bounds("save-button").width;
    assert!(width > 96.);
    assert_eq!(width, y.bounds("save-button").width);
    x.update(|w| w.set_multiple(false));
    y.update(|w| w.set("multiple", Value::Bool(false)).unwrap());
    assert!(x.find_path("next-button").is_err() && y.find_path("next-button").is_err());
    assert!(x.bounds("save-button").width > width);
    assert_eq!(x.bounds("save-button").width, y.bounds("save-button").width);
    x.update(|w| w.set_multiple(true));
    y.update(|w| w.set("multiple", Value::Bool(true)).unwrap());
    x.update(|app| app.set_locale_context(locale.clone()));
    y.update(|app| app.set_locale_context(locale.clone()));
    for tag in ["zh-CN", "en-US"] {
        locale.set_locale(tag)?;
        let terms =
            std::fs::read_to_string(format!("crates/xrack-game-editor/player/i18n/{tag}.ftl"))?;
        x.update(|_| {});
        y.update(|_| {});
        for (key, id) in [
            ("pause", "pause-button"),
            ("save", "save-button"),
            ("next", "next-button"),
        ] {
            let label = terms
                .lines()
                .find_map(|s| s.strip_prefix(&format!("{key} = ")))
                .unwrap();
            assert_eq!(x.node(id).text("text"), Some(label));
            assert_eq!(y.node(id).text("text"), Some(label));
        }
    }
    for (width, height, u, v) in [(390., 844., 0.75, 0.5), (852., 393., 0.5, 0.75)] {
        x.resize(Size::new(width, height));
        y.resize(Size::new(width, height));
        for root in [x.scene(), y.scene()] {
            fn order(node: &Node, out: &mut Vec<i64>) {
                if node.kind == ItemKind::Sprite2D {
                    out.push(99);
                }
                if node.kind == ItemKind::TileMap2D {
                    let transform =
                        xrack_runtime::TileGrid::for_node_property(node, "tile-transforms")
                            .and_then(|g| g.tile([0, 0]))
                            .unwrap_or(0);
                    if transform != 0 {
                        let grid = xrack_runtime::TileGrid::for_node(node).unwrap();
                        assert_eq!(grid.tile([0, 0]), Some(1));
                        assert_eq!(grid.tile([1, 0]), None);
                    }
                    out.push(transform);
                }
                for child in &node.children {
                    order(child, out);
                }
            }
            let mut layers = vec![];
            order(find(root, ItemKind::Camera2D).unwrap(), &mut layers);
            assert_eq!(layers, [0, 6, 99, 5]);
            let map = find(root, ItemKind::TileMap2D).unwrap();
            let sprite = find(root, ItemKind::Sprite2D).unwrap();
            fn stamp(n: &Node) -> Option<&Node> {
                if n.children
                    .iter()
                    .any(|child| child.kind == ItemKind::Sprite2D)
                {
                    return Some(n);
                }
                n.children.iter().find_map(stamp)
            }
            let stamp = stamp(root).unwrap();
            assert_eq!(stamp.number("transform-rotation"), Some(-35.));
            assert_eq!(
                stamp.length("transform-origin-x"),
                stamp.length("transform-origin-y")
            );
            assert_eq!(map.int("map-columns"), Some(2));
            assert_eq!(sprite.int("frame-index"), Some(1));
            assert_eq!(sprite.image_size("source"), [4, 2]);
            let expected = width.min((height - 146.) * 1.5) * 0.5;
            assert!((map.length("tile-width").unwrap() - expected).abs() < 0.01);
        }
        for (u, v) in [(0., 0.), (u, v)] {
            x.update(|c| c.invoke_move_on_map(u, v));
            y.update(|c| {
                c.invoke("move-on-map", &[Value::Float(u), Value::Float(v)])
                    .unwrap();
            });
        }
    }
    x.resize(size);
    y.resize(size);
    x.update(|c| {
        c.set_board_zoom(1.25);
        c.set_board_focus_x(8.);
    });
    y.update(|c| {
        c.set("board-zoom", Value::Float(1.25)).unwrap();
        c.set("board-focus-x", Value::Float(8.)).unwrap();
    });
    field_contact(&mut x, false, false)?;
    field_contact(&mut y, false, false)?;
    x.update(|c| {
        c.set_board_focus_x(70.);
        c.set_board_focus_z(-30.);
    });
    y.update(|c| {
        c.set("board-focus-x", Value::Float(70.)).unwrap();
        c.set("board-focus-z", Value::Float(-30.)).unwrap();
    });
    field_contact(&mut x, true, true)?;
    field_contact(&mut y, true, true)?;
    field_contact(&mut x, true, false)?;
    field_contact(&mut y, true, false)?;
    x.click("overview");
    y.click("overview");
    field_contact(&mut x, false, false)?;
    field_contact(&mut y, false, false)?;
    assert!(x.component().get_map_overview());
    assert_eq!(y.component().get("map-overview")?, Value::Bool(true));
    assert_eq!(*a.borrow(), *b.borrow());
    let events = a.borrow();
    assert_eq!(events.len(), 5, "{events:?}");
    for ((verb, x, z), [wx, wz]) in events.iter().zip([
        [9., 0.],
        [0., 6.],
        [8., 0.],
        [18. - 195. * 24. / (698. * 1.25), -2.4],
        [0., 0.],
    ]) {
        assert_eq!(verb, "move");
        assert!((x - wx).hypot(z - wz) < 1e-5, "{events:?}");
    }
    Ok(())
}

#[test]
fn mapped_keys_gamepad_and_deactivation_share_the_window_route()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{EventResult, GamepadEvent, KeyEvent, Vector3D, WindowStatus};
    #[derive(Debug, PartialEq)]
    enum Event {
        Key(String, bool),
        Pad(i64, bool, Vector3D, Vector3D, i64),
        Lost,
    }
    fn run<C: Component>(game: C) {
        let active = WindowStatus {
            active: true,
            ..Default::default()
        };
        game.publish_window_status(active);
        let mut ui = UiDriver::headless(game, Size::new(830., 540.));
        let mut key = KeyEvent {
            key: "d".into(),
            ..Default::default()
        };
        assert_eq!(ui.dispatch_focus_key(&key, true), EventResult::Accept);
        key.repeat = true;
        assert_eq!(ui.dispatch_focus_key(&key, true), EventResult::Reject);
        key.repeat = false;
        key.modifiers.control = true;
        assert_eq!(ui.dispatch_focus_key(&key, true), EventResult::Reject);
        assert_eq!(ui.dispatch_focus_key(&key, false), EventResult::Accept);
        let pad = GamepadEvent {
            device: 7,
            connected: true,
            left_stick: Vector3D::new(0.5, 0., 0.),
            right_stick: Vector3D::new(0., -0.75, 0.),
            buttons: 9,
            ..Default::default()
        };
        ui.update(|sender| sender.gamepad_changed(pad));
        ui.update(|sender| sender.gamepad_changed(GamepadEvent::disconnected(7)));
        ui.click("pause-button");
        key.modifiers.control = false;
        assert_eq!(ui.dispatch_focus_key(&key, true), EventResult::Reject);
        ui.update(|sender| sender.gamepad_changed(pad));
        ui.click("pause-button");
        ui.update(|sender| sender.publish_window_status(WindowStatus::default()));
        ui.update(|sender| sender.gamepad_changed(pad));
    }
    let mut native = StudioPlayer::new();
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let mut preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        entry,
        translations,
    )?;
    let live = program.create("StudioPlayer")?;
    let a = Rc::new(RefCell::new(vec![]));
    let b = Rc::new(RefCell::new(vec![]));
    let out = a.clone();
    native.on_input_key(move |key, down| {
        out.borrow_mut().push(Event::Key(key, down));
        true
    });
    let out = b.clone();
    live.on(
        "input-key",
        Rc::new(move |args| {
            let [Value::String(key), Value::Bool(down)] = args else {
                panic!("bad key")
            };
            out.borrow_mut().push(Event::Key(key.clone(), *down));
            Ok(Some(Value::Bool(true)))
        }),
    )?;
    let out = a.clone();
    let _pad = native
        .input_pad()
        .connect(move |(id, connected, left, right, buttons)| {
            out.borrow_mut()
                .push(Event::Pad(*id, *connected, *left, *right, *buttons));
        });
    let out = b.clone();
    let _pad_live = live.signal("input-pad")?.connect(move |args| {
        let [
            Value::Int(id),
            Value::Bool(connected),
            Value::Vector3D(left),
            Value::Vector3D(right),
            Value::Int(buttons),
        ] = args.as_slice()
        else {
            panic!("bad pad")
        };
        out.borrow_mut()
            .push(Event::Pad(*id, *connected, *left, *right, *buttons));
    });
    let out = a.clone();
    let _blur = native
        .release_inputs()
        .connect(move |_| out.borrow_mut().push(Event::Lost));
    let out = b.clone();
    let _blur_live = live
        .signal("release-inputs")?
        .connect(move |_| out.borrow_mut().push(Event::Lost));
    run(native);
    run(live);
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        a.borrow().as_slice(),
        &[
            Event::Key("d".into(), true),
            Event::Key("d".into(), false),
            Event::Pad(
                7,
                true,
                Vector3D::new(0.5, 0., 0.),
                Vector3D::new(0., -0.75, 0.),
                9
            ),
            Event::Pad(7, false, Vector3D::default(), Vector3D::default(), 0),
            Event::Lost,
        ]
    );
    Ok(())
}

#[test]
fn virtual_stick_and_action_share_two_contacts_without_moving_the_ground_target()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep};
    #[derive(Debug, PartialEq)]
    enum Event {
        Stick(f64, f64),
        Button(String, bool),
        Move,
    }
    fn gesture<C: Component>(game: C) -> Result<(), String> {
        let mut ui = UiDriver::headless(game, Size::new(390., 844.));
        fn contains(n: &xrack_runtime::Node, text: &str) -> bool {
            n.text("text") == Some(text) || n.children.iter().any(|child| contains(child, text))
        }
        let locale = xrack_runtime::LocaleContext::default();
        ui.update(|app| app.set_locale_context(locale.clone()));
        for lang in ["zh-CN", "en-US"] {
            locale.set_locale(lang).map_err(|e| e.to_string())?;
            ui.update(|_| {});
            let terms =
                std::fs::read_to_string(format!("crates/xrack-game-editor/player/i18n/{lang}.ftl"))
                    .map_err(|e| e.to_string())?;
            let label = terms
                .lines()
                .find_map(|l| l.strip_prefix("jump = "))
                .unwrap();
            assert!(contains(ui.scene(), label), "Missing jump prompt {lang}");
        }
        let touch = |ui: &mut UiDriver<C>, contact, phase, at| {
            ui.dispatch_pointer_event(PointerStep {
                contact,
                phase,
                at,
                device: PointerDevice::Touch,
                button: ContactButton::Primary,
            })
        };
        let center = [74., 672.];
        let edge = [122., 672.];
        let button = [334., 690.];
        touch(&mut ui, 1, ContactPhase::Down, center)?;
        touch(&mut ui, 1, ContactPhase::Move, edge)?;
        touch(&mut ui, 2, ContactPhase::Down, button)?;
        assert!(ui.advance_tick());
        touch(&mut ui, 2, ContactPhase::Up, button)?;
        touch(&mut ui, 1, ContactPhase::Cancel, edge)?;
        assert!(ui.advance_tick());
        touch(&mut ui, 3, ContactPhase::Down, button)?;
        ui.click("pause-button");
        touch(&mut ui, 3, ContactPhase::Up, button)?;
        ui.click("pause-button");
        assert!(ui.advance_tick());
        Ok(())
    }
    let mut native = StudioPlayer::new();
    native.set_touch_action("interact".into());
    native.set_jump_control(true);
    native.set_has_stick(true);
    let entry = "crates/xrack-game-editor/player/viewport.xr";
    let mut preview = xrack_compiler::prepare_preview_with_ui_modules(
        &std::fs::read_to_string(entry)?,
        entry,
        Default::default(),
        None,
    )?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        entry,
        translations,
    )?;
    let live = program.create("StudioPlayer")?;
    live.set("touch-action", Value::String("interact".into()))?;
    live.set("jump-control", Value::Bool(true))?;
    live.set("has-stick", Value::Bool(true))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    let _move = native.command().connect(move |(command, _, _)| {
        if command == "move" {
            out.borrow_mut().push(Event::Move);
        }
    });
    let out = b.clone();
    let _move_live = live.signal("command")?.connect(move |args| {
        if matches!(&args[0],Value::String(s) if s=="move") {
            out.borrow_mut().push(Event::Move);
        }
    });
    let out = a.clone();
    let _button = native
        .input_action()
        .connect(move |(name, down)| out.borrow_mut().push(Event::Button(name.clone(), *down)));
    let out = b.clone();
    let _button_live = live.signal("input-action")?.connect(move |args| {
        let [Value::String(name), Value::Bool(down)] = args.as_slice() else {
            panic!("bad button")
        };
        out.borrow_mut().push(Event::Button(name.clone(), *down));
    });
    let out = a.clone();
    let _stick = native
        .input_stick()
        .connect(move |(x, z)| out.borrow_mut().push(Event::Stick(*x, *z)));
    let out = b.clone();
    let _stick_live = live.signal("input-stick")?.connect(move |args| {
        let [Value::Float(x), Value::Float(z)] = args.as_slice() else {
            panic!("bad stick")
        };
        out.borrow_mut().push(Event::Stick(*x, *z));
    });
    gesture(native)?;
    gesture(live)?;
    assert_eq!(*a.borrow(), *b.borrow());
    let down = || Event::Button("interact".into(), true);
    let up = || Event::Button("interact".into(), false);
    assert_eq!(
        a.borrow().as_slice(),
        &[
            down(),
            Event::Stick(1., 0.),
            up(),
            Event::Stick(0., 0.),
            down(),
            up()
        ]
    );
    Ok(())
}
