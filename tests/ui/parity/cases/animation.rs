use crate::*;

#[test]
fn animation_targets_and_timing_match_generated_scene() {
    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("AnimationsDemo")
        .unwrap();
    let mut generated = layout_ui::AnimationsDemo::new();

    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert!(interpreted.dispatch("toggle", "clicked"));
    assert!(generated.dispatch("toggle", "clicked"));
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert!(interpreted.dispatch("motion", "clicked"));
    assert!(generated.dispatch("motion", "clicked"));
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn animated_hand_follows_cards_across_moves_inserts_removals_and_retargeting() {
    use std::time::Duration;
    use xrack_runtime::{SceneTransition, VecModel};

    fn exercise(ui: &mut impl Component, cards: VecModel<String>) {
        let time = Duration::from_millis;
        let check = |scene: &Node, expected: &[(&str, f32)]| {
            let rows = &scene.children[0].children;
            assert_eq!(rows.len(), expected.len());
            for (row, &(text, x)) in rows.iter().zip(expected) {
                assert_eq!(row.text("text"), Some(text));
                assert_eq!(row.length("x"), Some(x), "card {text}");
            }
        };
        let initial = ui.render_shared();
        assert!(cards.move_row(2, 0));
        let moved = ui.render_shared();
        let mut motion = SceneTransition::between(&initial, &moved);
        check(
            &motion.frame(&moved, time(50)),
            &[("C", 40.), ("A", 20.), ("B", 60.)],
        );

        // B disappears and A changes direction before its first move completes.
        assert_eq!(cards.remove(2).as_deref(), Some("B"));
        assert!(cards.move_row(1, 0));
        let reversed = ui.render_shared();
        motion.retarget(&moved, &reversed, time(50));
        check(
            &motion.frame(&reversed, time(50)),
            &[("A", 20.), ("C", 40.)],
        );
        check(
            &motion.frame(&reversed, time(100)),
            &[("A", 10.), ("C", 40.)],
        );

        // Reusing a label does not give the inserted card the deleted row's track.
        assert!(cards.insert(0, "B".into()));
        let inserted = ui.render_shared();
        motion.retarget(&reversed, &inserted, time(100));
        let half = motion.frame(&inserted, time(150));
        check(&half, &[("B", 0.), ("A", 25.), ("C", 60.)]);
        assert!(ui.dispatch_at(&half, &[0, 2], "clicked"));
        assert!(!motion.running(time(200)));
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("AnimatedHand")
        .unwrap();
    let mut generated = expressions_ui::AnimatedHand::new();
    let a = interpreted.string_model("cards").unwrap();
    let b = generated.model_cards();
    exercise(&mut interpreted, a);
    exercise(&mut generated, b);
    assert_eq!(
        interpreted.get("chosen").unwrap(),
        Value::String("C".into())
    );
    assert_eq!(generated.get_chosen(), "C");
}

#[test]
fn animation_metadata_and_enabled_reads_match_across_optimization() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{Animation, Easing};

    let raw = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let interpret = |module: &xrack_compiler::mlir::Module| {
        Program::from_module(module)
            .unwrap()
            .create("AnimationTimingParity")
            .unwrap()
    };
    let unoptimized = interpret(&raw);
    let optimized = interpret(&raw.optimize().unwrap());
    let instances = [&unoptimized, &optimized];
    let reads = [
        Rc::new(RefCell::new(Vec::new())),
        Rc::new(RefCell::new(Vec::new())),
    ];
    for (ui, reads) in instances.into_iter().zip(&reads) {
        ui.on("motion", {
            let reads = reads.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*tag);
                Ok(Some((*tag != 4).into()))
            })
        })
        .unwrap();
    }
    let mut generated = expressions_ui::AnimationTimingParity::new();
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    generated.on_motion({
        let reads = compiled_reads.clone();
        move |tag| {
            reads.borrow_mut().push(tag);
            tag != 4
        }
    });
    let expected = generated.render_shared();
    let node = &expected.children[0];
    assert_eq!(node.common.animations().len(), 1);
    assert_eq!(
        node.common.animation("y"),
        Some(&Animation::new(0, 20, Easing::LINEAR))
    );
    let timing = node.common.state_timings()["width"];
    assert_eq!(timing.enter, Some(Animation::new(40, 0, Easing::LINEAR)));
    assert_eq!(timing.exit, None);
    for ui in instances {
        assert_same_scene(&ui.try_render().unwrap(), &expected);
    }
    for reads in reads.iter().chain([&compiled_reads]) {
        assert_eq!(reads.take(), [3, 4, 1, 2]);
    }
    for ui in instances {
        assert_same_scene(&ui.try_render().unwrap(), &generated.render_shared());
    }
    for reads in reads.iter().chain([&compiled_reads]) {
        assert!(reads.take().is_empty());
    }
}

#[test]
fn standalone_mlir_rejects_conflicting_controls_and_animation_targets() {
    use xrack_compiler::mlir::{Module, lower};

    let source = r#"
        export component App inherits Window {
            in-out property <int> selected: 0;
            choice := ComboBox {
                model <- ["one", "two"];
                edit-text <- "draft";
                current-index <-> root.selected;
            }
            panel := Rectangle {
                animate x, width { duration: 120ms; }
            }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = lower(&document, "visual-writes.xr").unwrap();
    let module = Module::parse(&raw).unwrap();
    let mut ui = Program::from_module(&module)
        .unwrap()
        .create("App")
        .unwrap();
    assert!(xrack_compiler::codegen::generate(&module).is_ok());
    assert!(ui.control_at(
        &ui.render_shared(),
        &[0],
        xrack_runtime::ControlAction::Select(1)
    ));
    assert_eq!(ui.get("selected"), Ok(1_i64.into()));

    for (before, after, expected) in [
        (
            "name = \"edit-text\"",
            "name = \"current-value\"",
            "ComboBox selection accepts either current-index or current-value",
        ),
        (
            "name = \"width\"",
            "name = \"visible\"",
            "cannot animate `Rectangle.visible`",
        ),
        (
            "name = \"width\"",
            "name = \"typo\"",
            "cannot animate `Rectangle.typo`",
        ),
    ] {
        let malformed = raw.replace(before, after);
        assert_ne!(malformed, raw);
        let diagnostic = Module::parse(&malformed).unwrap_err();
        assert!(diagnostic.contains("visual-writes.xr"), "{diagnostic}");
        assert!(diagnostic.contains(expected), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&malformed).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
    let duplicate = raw.replace("name = \"width\"", "name = \"x\"");
    let diagnostic = Module::parse(&duplicate).unwrap_err();
    assert!(
        diagnostic.contains("animation requires a nonempty, unique property name"),
        "{diagnostic}"
    );
    assert_eq!(
        xrack_interpreter::load_mlir(&duplicate).err(),
        Some(xrack_interpreter::Error::Invalid(diagnostic))
    );
}

#[test]
fn animated_image_equality_matches_across_file_and_host_representations() {
    use expressions_ui::{ComparedCard, ComparedPicture, ImageRecordEqualityParity};
    use xrack_runtime::{Image, ImageAsset, RecordValue};

    let file = standalone_media_module("animated-image-equality");
    let load_animation = || {
        xrack_interpreter::load_mlir_file(&file)
            .unwrap()
            .create("AnimatedImageDemo")
            .unwrap()
            .get("animation")
            .unwrap()
    };
    let loaded = load_animation();
    assert!(matches!(loaded, Value::ImageAsset(ImageAsset::Animated(_))));
    let embedded = media_ui::AnimatedImageDemo::new().get_animation();
    assert!(matches!(embedded, Image::Animated(_)));

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ImageRecordEqualityParity")
        .unwrap();
    let mut generated = ImageRecordEqualityParity::new();
    let dynamic_card = |image| {
        let picture = RecordValue::new(
            "ComparedPicture",
            [("source".into(), image), ("score".into(), 1.0.into())].into(),
        );
        Value::Record(RecordValue::new(
            "ComparedCard",
            [("picture".into(), Value::Record(picture))].into(),
        ))
    };
    let compiled_card = |source| ComparedCard {
        picture: ComparedPicture { source, score: 1.0 },
    };
    interpreted.set("original", dynamic_card(loaded)).unwrap();
    generated.set_original(compiled_card(embedded.clone()));
    for (dynamic, compiled, equal) in [
        (Value::Image(embedded.clone()), embedded.clone(), true),
        (Value::Image(Image::Empty), Image::Empty, false),
        (load_animation(), embedded, true),
    ] {
        interpreted.set("candidate", dynamic_card(dynamic)).unwrap();
        generated.set_candidate(compiled_card(compiled));
        for (name, result, expected) in [
            ("same-source", generated.get_same_source(), equal),
            ("same-record", generated.get_same_record(), equal),
            ("different-record", generated.get_different_record(), !equal),
        ] {
            assert_eq!(result, expected, "generated {name}");
            assert_eq!(interpreted.get(name), Ok(result.into()), "{name}");
        }
    }
}

#[test]
fn animated_image_state_source_controls_playback_and_completion() {
    use std::time::{Duration, Instant};
    use xrack_runtime::ImagePlaybackQueue;

    let file = standalone_media_module("animated-image-state");
    let media = xrack_interpreter::load_mlir_file(&file).unwrap();
    let animation = media
        .create("AnimatedImageDemo")
        .unwrap()
        .get("animation")
        .unwrap();
    let generated_animation = media_ui::AnimatedImageDemo::new().get_animation();
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("AnimatedImageStateParity")
        .unwrap();
    let mut generated = expressions_ui::AnimatedImageStateParity::new();
    actual.set("animation", animation).unwrap();
    generated.set_animation(generated_animation);
    let end = Instant::now() + Duration::from_secs(1);
    for ui in [&actual as &dyn Component, &generated] {
        let scene = ui.render_shared();
        for id in ["empty-handler", "no-handler"] {
            let mut queue = ImagePlaybackQueue::default();
            let playback = scene.find(id).unwrap().image_playback().unwrap();
            queue.sync(end - Duration::from_secs(1), [(&playback, true)]);
            assert!(queue.advance(end));
            assert!(!queue.next_finished().unwrap().finish(), "{id}");
        }
    }
    let mut actual_queue = ImagePlaybackQueue::default();
    let mut generated_queue = ImagePlaybackQueue::default();
    let now = Instant::now();
    let sync = |queue: &mut ImagePlaybackQueue, ui: &dyn Component, now| {
        let scene = ui.render_shared();
        let image = scene.find("player").unwrap();
        queue.sync(
            now,
            image.image_playback().as_ref().map(|slot| (slot, true)),
        );
    };
    sync(&mut actual_queue, &actual, now);
    sync(&mut generated_queue, &generated, now);
    assert!(actual_queue.deadline().is_none());
    assert!(generated_queue.deadline().is_none());

    actual.set("show-animation", true.into()).unwrap();
    generated.set_show_animation(true);
    assert_same_scene(&actual.render(), &generated.render());
    sync(&mut actual_queue, &actual, now);
    sync(&mut generated_queue, &generated, now);
    assert!(generated_queue.deadline().is_some());
    assert_eq!(actual_queue.deadline(), generated_queue.deadline());
    assert!(generated.get_frame_total() > 1);
    assert_eq!(
        actual.get("frame-total"),
        Ok(generated.get_frame_total().into())
    );

    let end = now + Duration::from_secs(1);
    for queue in [&mut actual_queue, &mut generated_queue] {
        assert!(queue.advance(end));
        assert!(queue.next_finished().unwrap().finish());
        assert!(queue.next_finished().is_none());
        assert!(queue.deadline().is_none());
    }
    assert_eq!(actual.get("completions"), Ok(1_i64.into()));
    assert_eq!(generated.get_completions(), 1);

    actual.set("show-animation", false.into()).unwrap();
    generated.set_show_animation(false);
    sync(&mut actual_queue, &actual, end);
    sync(&mut generated_queue, &generated, end);
    assert_eq!(actual.get("frame-total"), Ok(0_i64.into()));
    assert_eq!(generated.get_frame_total(), 0);
    assert!(actual_queue.deadline().is_none());
    assert!(generated_queue.deadline().is_none());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn media_assets_and_gif_clock_match_generated_components() {
    use std::time::{Duration, Instant};
    use xrack_runtime::ImagePlaybackQueue;

    let file = standalone_media_module("media");
    let program = xrack_interpreter::load_mlir_file(&file).unwrap();
    let interpreted_scene = program.create("MediaDemo").unwrap().try_render().unwrap();
    let compiled_scene = media_ui::MediaDemo::new().render();
    let mut badge = interpreted_scene.find("badge").unwrap().clone();
    let commands = badge.text("commands").unwrap();
    let actual = badge.vector_path_geometry(commands).unwrap();
    let expected = compiled_scene
        .find("badge")
        .unwrap()
        .vector_path_geometry(commands)
        .unwrap();
    assert_eq!(actual, expected);
    assert!(!actual.1.is_empty());
    badge.write_input("commands", "M0 0 L1 1");
    assert!(
        badge
            .vector_path_geometry(badge.text("commands").unwrap())
            .is_none()
    );

    let mut interpreted = program.create("NineSliceDemo").unwrap();
    let mut generated = media_ui::NineSliceDemo::new();
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    assert!(interpreted.dispatch("cycle-horizontal", "clicked"));
    assert!(generated.dispatch("cycle-horizontal", "clicked"));
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());

    let interpreted = program.create("AnimatedImageDemo").unwrap();
    let mut generated = media_ui::AnimatedImageDemo::new();
    interpreted.set("passes", Value::Int(1)).unwrap();
    generated.set_passes(1);
    let mut interpreted_queue = ImagePlaybackQueue::default();
    let mut generated_queue = ImagePlaybackQueue::default();
    let started = Instant::now();
    for ms in [0, 100, 210, 270] {
        let now = started + Duration::from_millis(ms);
        for (queue, scene) in [
            (&mut interpreted_queue, interpreted.try_render().unwrap()),
            (&mut generated_queue, generated.render_shared()),
        ] {
            queue.sync(
                now,
                scene.children[1]
                    .image_playback()
                    .as_ref()
                    .map(|slot| (slot, true)),
            );
            queue.advance(now);
            if let Some(finished) = queue.next_finished() {
                assert!(finished.finish());
            }
        }
        let interpreted_scene = interpreted.try_render().unwrap();
        let generated_scene = generated.render();
        let actual = interpreted_scene.children[1].image_asset("source").unwrap();
        let expected = generated_scene.children[1].image_asset("source").unwrap();
        assert_eq!(actual.frame_count(), expected.frame_count());
        for frame in 0..actual.frame_count() {
            assert_eq!(actual.frame(frame), expected.frame(frame));
        }
        assert_eq!(
            interpreted.get("frame"),
            Ok(Value::Int(generated.get_frame()))
        );
        assert_eq!(
            interpreted.get("frame-total"),
            Ok(Value::Int(generated.get_frame_total()))
        );
        assert_eq!(
            interpreted.get("completions"),
            Ok(Value::Int(generated.get_completions()))
        );
    }
    assert_eq!(interpreted.get("completions"), Ok(Value::Int(1)));
    assert!(interpreted_queue.deadline().is_none());

    let source = std::fs::read_to_string("examples/media/media.xr")
        .unwrap()
        .replace("nine-slice(4 6 8 10)", "nine-slice(400)");
    let path = file.with_file_name("invalid.mlir");
    let filename = path.to_str().unwrap();
    let document = xrack_compiler::parse(&source).unwrap();
    let module = xrack_compiler::mlir::lower_module(&document, filename).unwrap();
    std::fs::write(&path, module.to_mlir()).unwrap();
    let error = xrack_interpreter::load_mlir_file(path).err().unwrap();
    assert!(error.to_string().contains("must leave a nonempty center"));
}

#[test]
fn timer_start_stop_restart_and_one_shot_match_compiled_delivery() {
    use controls_ui::TimerDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::TimerQueue;

    let mut actual = interpret_controls_fixture("TimerDemo");
    let mut expected = TimerDemo::new();
    let mut actual_queue = TimerQueue::default();
    let mut expected_queue = TimerQueue::default();
    let started = Instant::now();
    let time = |ms| started + Duration::from_millis(ms);
    let compare = |actual: &Instance, expected: &TimerDemo| {
        for (name, value) in [
            ("remaining", Value::Int(expected.get_remaining())),
            ("pulses", Value::Int(expected.get_pulses())),
            ("ticking", Value::Bool(expected.get_ticking())),
            ("pulse-pending", Value::Bool(expected.get_pulse_pending())),
        ] {
            assert_eq!(actual.get(name), Ok(value), "{name}");
        }
    };
    sync_test_timers(&mut actual_queue, &actual, started);
    sync_test_timers(&mut expected_queue, &expected, started);
    assert_eq!(
        actual.render_shared().children.len(),
        expected.render_shared().children.len()
    );
    assert_eq!(actual_queue.deadline(), Some(time(250)));
    assert_eq!(actual_queue.deadline(), expected_queue.deadline());
    assert!(actual_queue.next_due(time(249)).is_none());
    assert!(actual_queue.next_due(time(250)).unwrap().fire());
    assert!(expected_queue.next_due(time(250)).unwrap().fire());
    compare(&actual, &expected);

    assert!(actual.dispatch("pause-countdown", "clicked"));
    assert!(expected.dispatch("pause-countdown", "clicked"));
    sync_test_timers(&mut actual_queue, &actual, time(300));
    sync_test_timers(&mut expected_queue, &expected, time(300));
    assert!(actual_queue.next_due(time(900)).is_none());
    assert!(expected_queue.next_due(time(900)).is_none());

    assert!(actual.dispatch("start-pulse", "clicked"));
    assert!(expected.dispatch("start-pulse", "clicked"));
    sync_test_timers(&mut actual_queue, &actual, time(900));
    sync_test_timers(&mut expected_queue, &expected, time(900));
    assert!(actual_queue.next_due(time(1020)).unwrap().fire());
    assert!(expected_queue.next_due(time(1020)).unwrap().fire());
    compare(&actual, &expected);
    assert_eq!(actual.get("pulse-pending"), Ok(Value::Bool(false)));
    assert_eq!(actual.get("pulses"), Ok(Value::Int(1)));

    assert!(actual.dispatch("resume-countdown", "clicked"));
    assert!(expected.dispatch("resume-countdown", "clicked"));
    sync_test_timers(&mut actual_queue, &actual, time(1100));
    sync_test_timers(&mut expected_queue, &expected, time(1100));
    assert!(actual.dispatch("resume-countdown", "clicked"));
    assert!(expected.dispatch("resume-countdown", "clicked"));
    sync_test_timers(&mut actual_queue, &actual, time(1200));
    sync_test_timers(&mut expected_queue, &expected, time(1200));
    assert_eq!(actual_queue.deadline(), Some(time(1350)));
    assert_eq!(actual_queue.deadline(), expected_queue.deadline());
    let stale = actual_queue.next_due(time(1350)).unwrap();
    let expected_stale = expected_queue.next_due(time(1350)).unwrap();
    assert!(actual.dispatch("restart-countdown", "clicked"));
    assert!(expected.dispatch("restart-countdown", "clicked"));
    assert!(!stale.fire());
    assert!(!expected_stale.fire());
    compare(&actual, &expected);
    assert_eq!(actual.get("remaining"), Ok(Value::Int(4)));
    sync_test_timers(&mut actual_queue, &actual, time(1350));
    sync_test_timers(&mut expected_queue, &expected, time(1350));
    assert_eq!(actual_queue.deadline(), Some(time(1600)));
    assert_eq!(actual_queue.deadline(), expected_queue.deadline());
}

#[test]
fn timer_restart_during_config_evaluation_rejects_the_old_tick() {
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use xrack_runtime::TimerQueue;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TimerRevisionParity")
        .unwrap();
    let mut generated = expressions_ui::TimerRevisionParity::new();
    let mut actual_queue = TimerQueue::default();
    let mut generated_queue = TimerQueue::default();
    let start = Instant::now();
    actual_queue.sync(start, &actual.render_shared().timers());
    generated_queue.sync(start, &generated.render_shared().timers());
    let due = start + Duration::from_millis(10);
    let actual_tick = actual_queue.next_due(due).unwrap();
    let generated_tick = generated_queue.next_due(due).unwrap();
    actual
        .on("interval", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.invoke("restart", &[]).unwrap();
                }
                Ok(Some(10.into()))
            })
        })
        .unwrap();
    generated.on_interval({
        let owner = generated.as_weak();
        let restart = Cell::new(true);
        move || {
            if restart.replace(false) {
                owner.upgrade().unwrap().invoke_restart();
            }
            10
        }
    });
    let rejected = [!actual_tick.fire(), !generated_tick.fire()];
    assert_eq!(rejected, [true, true]);
    assert_eq!(actual.get("ticks"), Ok(0_i64.into()));
    assert_eq!(generated.get_ticks(), 0);
    assert_eq!(actual.get("running"), Ok(true.into()));
    assert!(generated.get_running());

    actual_queue.sync(due, &actual.render_shared().timers());
    generated_queue.sync(due, &generated.render_shared().timers());
    let next = due + Duration::from_millis(10);
    assert_eq!(actual_queue.deadline(), Some(next));
    assert_eq!(generated_queue.deadline(), Some(next));
    assert!(actual_queue.next_due(next).unwrap().fire());
    assert!(generated_queue.next_due(next).unwrap().fire());
    assert_eq!(actual.get("ticks"), Ok(1_i64.into()));
    assert_eq!(generated.get_ticks(), 1);
    assert_eq!(actual.get("running"), Ok(false.into()));
    assert!(!generated.get_running());
    assert_eq!(actual.get("running-at-tick"), Ok(false.into()));
    assert!(!generated.get_running_at_tick());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn timer_start_only_samples_running_when_it_needs_to() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TimerCommandReadParity")
        .unwrap();
    let mut generated = expressions_ui::TimerCommandReadParity::new();
    let actual_reads = Rc::new(Cell::new(0));
    let generated_reads = Rc::new(Cell::new(0));
    let read = |reads: &Cell<i32>| {
        reads.set(reads.get() + 1);
        true
    };
    actual
        .on("initial-running", {
            let reads = actual_reads.clone();
            Rc::new(move |_| Ok(Some(read(&reads).into())))
        })
        .unwrap();
    generated.on_initial_running({
        let reads = generated_reads.clone();
        move || read(&reads)
    });

    actual.invoke("restart", &[]).unwrap();
    generated.invoke_restart();
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    actual.set("running", true.into()).unwrap();
    generated.set_running(true);
    actual.invoke("stop", &[]).unwrap();
    generated.invoke_stop();
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    actual.set("running", true.into()).unwrap();
    generated.set_running(true);
    actual.invoke("start", &[]).unwrap();
    generated.invoke_start();
    assert_eq!((actual_reads.get(), generated_reads.get()), (0, 0));
    assert_eq!(actual.get("running"), Ok(true.into()));
    assert!(generated.get_running());
    assert_eq!(actual.take_error(), None);
}
