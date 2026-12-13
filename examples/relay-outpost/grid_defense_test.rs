use build_grid_probe_ui::BuildGridProbe;
use command_replay_probe_ui::CommandReplayProbe;
use game_random_probe_ui::GameRandomProbe;
use grid_defense_ui::GridDefense;
use tile_level_probe_ui::TileLevelProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, name: &str, component: &str) -> TestResult<Instance> {
    let file = format!("examples/relay-outpost/{name}");
    let preview = xrack_compiler::prepare_preview(source, &file, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn compare<const N: usize>(live: &Instance, values: [(&str, Value); N]) -> TestResult {
    for (name, expected) in values {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn an_entire_footprint_is_rejected_if_any_cell_or_protected_route_is_blocked() -> TestResult {
    let mut aot = BuildGridProbe::new();
    let live = interpreted(
        include_str!("build-grid-probe.xr"),
        "build-grid-probe.xr",
        "BuildGridProbe",
    )?;
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    let place = |native: &mut BuildGridProbe,
                 cell: i64,
                 width: i64,
                 height: i64,
                 expected: &str|
     -> TestResult {
        assert_eq!(
            native.invoke_place("wall".into(), cell, width, height),
            expected
        );
        assert_eq!(
            live.invoke(
                "place",
                &[
                    Value::String("wall".into()),
                    cell.into(),
                    width.into(),
                    height.into(),
                ]
            )?,
            Some(Value::String(expected.into()))
        );
        compare(
            &live,
            [
                ("revision", native.get_revision().into()),
                ("count", native.get_count().into()),
                ("length", native.get_length().into()),
            ],
        )
    };
    for (cell, width, expected) in [
        (14, 2, "invalid"),
        (7, 2, "occupied"),
        (12, 2, "unreachable"),
    ] {
        place(&mut aot, cell, width, 1, expected)?;
        assert_eq!(
            (aot.get_revision(), aot.get_count(), aot.get_length()),
            (1, 0, 4)
        );
    }
    for cell in [7, 12, 13] {
        assert!(aot.invoke_open(cell));
        assert_eq!(live.invoke("open", &[cell.into()])?, Some(true.into()));
    }

    aot.set_reserve(true);
    live.set("reserve", true.into())?;
    place(&mut aot, 11, 1, 2, "unreachable")?;
    assert_eq!(aot.get_revision(), 1);
    aot.set_reserve(false);
    live.set("reserve", false.into())?;
    place(&mut aot, 11, 1, 2, "placed")?;
    assert_eq!(
        (aot.get_revision(), aot.get_count(), aot.get_length()),
        (2, 1, 6)
    );
    place(&mut aot, 5, 1, 1, "duplicate")?;
    for cell in [11, 16] {
        assert!(!aot.invoke_open(cell));
        assert_eq!(live.invoke("open", &[cell.into()])?, Some(false.into()));
    }

    aot.set_columns(4);
    live.set("columns", 4_i64.into())?;
    assert!(!aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(false.into()));
    assert_eq!(
        (aot.get_revision(), aot.get_count(), aot.get_length()),
        (2, 1, 6)
    );
    assert!(aot.invoke_remove("wall".into()));
    assert_eq!(
        live.invoke("remove", &[Value::String("wall".into())])?,
        Some(true.into())
    );
    compare(
        &live,
        [
            ("revision", 3_i64.into()),
            ("count", 0_i64.into()),
            ("length", 4_i64.into()),
        ],
    )
}

#[test]
fn a_traveler_finishes_its_reserved_edge_and_spends_leftover_distance() -> TestResult {
    let mut aot = BuildGridProbe::new();
    let live = interpreted(
        include_str!("build-grid-probe.xr"),
        "build-grid-probe.xr",
        "BuildGridProbe",
    )?;
    assert!(aot.invoke_reset());
    live.invoke("reset", &[])?;
    for (distance, cell, next, fraction) in [
        (0.25, 10_i64, 11_i64, 0.25_f64),
        (0.75, 11, -1, 0.0),
        (5.0, 14, -1, 0.0),
    ] {
        aot.invoke_walk(distance);
        live.invoke("walk", &[distance.into()])?;
        assert_eq!(
            (aot.get_cell(), aot.get_next(), aot.get_fraction()),
            (cell, next, fraction)
        );
        compare(
            &live,
            [
                ("cell", cell.into()),
                ("next", next.into()),
                ("fraction", fraction.into()),
            ],
        )?;
        if cell == 10 {
            assert_eq!(aot.invoke_place("north".into(), 6, 1, 1), "placed");
            assert_eq!(
                live.invoke(
                    "place",
                    &[
                        Value::String("north".into()),
                        6_i64.into(),
                        1_i64.into(),
                        1_i64.into()
                    ]
                )?,
                Some(Value::String("placed".into())),
            );
        }
    }
    Ok(())
}

fn check_game(aot: &GridDefense, live: &Instance) -> TestResult {
    compare(
        live,
        [
            ("running", aot.get_running().into()),
            ("won", aot.get_won().into()),
            ("lost", aot.get_lost().into()),
            ("credits", aot.get_credits().into()),
            ("route-length", aot.get_route_length().into()),
            ("revision", aot.get_revision().into()),
            ("tower-count", aot.get_tower_count().into()),
            ("first-cell", aot.get_first_cell().into()),
            ("first-next", aot.get_first_next().into()),
            ("first-position", aot.get_first_position().into()),
            ("occupied", aot.get_occupied().into()),
            ("hits", aot.get_hits().into()),
            ("hull", aot.get_hull().into()),
            ("active-seed", aot.get_active_seed().into()),
            ("salvage", aot.get_salvage().into()),
            ("first-color", aot.get_first_color().into()),
            ("custom-map", aot.get_custom_map().into()),
        ],
    )
}

#[test]
fn building_in_both_views_reroutes_safely_and_towers_can_clear_the_level() -> TestResult {
    let viewport = Size::new(768.0, 449.0);
    let mut native = GridDefense::new();
    native.set_automatic(false);
    let mut aot = UiDriver::headless(native, viewport);
    let instance = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    instance.set("automatic", false.into())?;
    let mut live = UiDriver::headless(instance, viewport);
    let choke = Point2D::new(Length(140.0), Length(100.0));
    aot.update(|app| assert!(!app.invoke_build_radar(choke)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build-radar", &[choke.into()]).unwrap(),
            Some(false.into())
        )
    });
    assert_eq!(aot.component().get_credits(), 9);
    assert_eq!(
        aot.node("notice-label").text("text"),
        Some("Would block an active route")
    );
    check_game(aot.component(), live.component())?;

    let mut position = Point2D::default();
    aot.update(|app| {
        position = app.invoke_view_point(21);
        assert!(app.invoke_build_view(position));
    });
    live.update(|app| {
        assert_eq!(
            app.invoke("build-view", &[position.into()]).unwrap(),
            Some(true.into())
        )
    });
    assert_eq!(
        (
            aot.component().get_route_length(),
            aot.component().get_credits()
        ),
        (9, 6)
    );
    check_game(aot.component(), live.component())?;
    aot.click("launch-button");
    live.click("launch-button");
    aot.click("step-button");
    live.click("step-button");
    let previous = aot.component().get_first_position();
    let reserved = aot.component().get_first_next();
    assert_eq!(reserved, 17);
    aot.update(|app| assert!(!app.invoke_build(reserved)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build", &[reserved.into()]).unwrap(),
            Some(false.into())
        )
    });
    let unchanged_revision = aot.component().get_revision();
    check_game(aot.component(), live.component())?;

    aot.update(|app| assert!(app.invoke_build_view(position)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build-view", &[position.into()]).unwrap(),
            Some(true.into())
        )
    });
    assert_eq!(aot.component().get_revision(), unchanged_revision + 1);
    assert_eq!(aot.component().get_route_length(), 7);
    assert_eq!(aot.component().get_first_position(), previous);
    assert_eq!(aot.component().get_first_next(), reserved);
    check_game(aot.component(), live.component())?;

    let corner = Point2D::new(Length(60.0), Length(60.0));
    aot.update(|app| assert!(app.invoke_build_radar(corner)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build-radar", &[corner.into()]).unwrap(),
            Some(true.into())
        )
    });
    for _ in 0..60 {
        if !aot.component().get_running() {
            break;
        }
        aot.click("step-button");
        live.click("step-button");
        check_game(aot.component(), live.component())?;
    }
    assert!(aot.component().get_won());
    assert_eq!(
        (aot.component().get_hull(), aot.component().get_hits()),
        (3, 5)
    );
    Ok(())
}

#[test]
fn command_tapes_preserve_same_tick_order_empty_ticks_and_a_terminal_batch() -> TestResult {
    let mut aot = CommandReplayProbe::new();
    let live = interpreted(
        include_str!("command-replay-probe.xr"),
        "command-replay-probe.xr",
        "CommandReplayProbe",
    )?;
    let submit = |app: &mut CommandReplayProbe, name: &str, value: i64| -> TestResult {
        assert!(app.invoke_submit(name.into(), value));
        assert_eq!(
            live.invoke("submit", &[Value::String(name.into()), value.into()])?,
            Some(true.into())
        );
        Ok(())
    };
    let take = |app: &mut CommandReplayProbe, step: bool| -> TestResult {
        app.invoke_take(step);
        live.invoke("take", &[step.into()])?;
        compare(
            &live,
            [
                ("tick", app.get_tick().into()),
                ("available", app.get_available().into()),
                ("simulates", app.get_simulates().into()),
                ("frame-tick", app.get_frame_tick().into()),
                ("dispatched", Value::String(app.get_dispatched().into())),
                ("mode", Value::String(app.get_mode().into())),
            ],
        )
    };

    aot.invoke_record();
    live.invoke("record", &[])?;
    submit(&mut aot, "build", 21)?;
    submit(&mut aot, "launch", 0)?;
    for _ in 0..2 {
        assert!(aot.invoke_tick_once());
        assert_eq!(live.invoke("tick-once", &[])?, Some(true.into()));
    }
    submit(&mut aot, "remove", 21)?;
    aot.invoke_save();
    live.invoke("save", &[])?;
    submit(&mut aot, "future", 99)?;
    assert!(aot.invoke_restore());
    assert_eq!(live.invoke("restore", &[])?, Some(true.into()));
    aot.invoke_corrupt();
    live.invoke("corrupt", &[])?;
    assert!(!aot.invoke_restore());
    assert_eq!(live.invoke("restore", &[])?, Some(false.into()));
    assert_eq!(
        (aot.get_total(), aot.get_commands(), aot.get_saved_groups()),
        (2, 3, 2)
    );

    assert!(aot.invoke_play());
    assert_eq!(live.invoke("play", &[])?, Some(true.into()));
    take(&mut aot, false)?;
    assert_eq!(aot.get_dispatched(), "build:21;launch:0;");
    assert!(aot.get_simulates());
    aot.invoke_pause();
    live.invoke("pause", &[])?;
    take(&mut aot, false)?;
    assert!(!aot.get_available());
    assert_eq!(aot.get_tick(), 1);
    take(&mut aot, true)?;
    assert!(aot.get_simulates());
    assert_eq!(aot.get_frame_tick(), 1);
    assert_eq!(aot.get_dispatched(), "build:21;launch:0;");
    take(&mut aot, true)?;
    assert!(aot.get_available());
    assert!(!aot.get_simulates());
    assert_eq!(aot.get_mode(), "finished");
    assert_eq!(aot.get_dispatched(), "build:21;launch:0;remove:21;");

    assert!(aot.invoke_play());
    assert_eq!(live.invoke("play", &[])?, Some(true.into()));
    take(&mut aot, false)?;
    assert!(
        aot.get_dispatched()
            .ends_with("remove:21;build:21;launch:0;")
    );
    Ok(())
}

#[test]
fn partial_recordings_cannot_play_after_exhaustion_or_a_configuration_change() -> TestResult {
    let mut aot = CommandReplayProbe::new();
    let live = interpreted(
        include_str!("command-replay-probe.xr"),
        "command-replay-probe.xr",
        "CommandReplayProbe",
    )?;
    aot.set_command_cap(1);
    live.set("command-cap", 1_i64.into())?;
    aot.invoke_record();
    live.invoke("record", &[])?;
    for (value, accepted) in [(21_i64, true), (9, false)] {
        assert_eq!(aot.invoke_submit("build".into(), value), accepted);
        assert_eq!(
            live.invoke("submit", &[Value::String("build".into()), value.into()])?,
            Some(accepted.into())
        );
    }
    assert!(aot.get_full());
    assert!(!aot.get_playable());
    compare(&live, [("full", true.into()), ("playable", false.into())])?;
    aot.invoke_record();
    live.invoke("record", &[])?;
    assert!(aot.invoke_tick_once());
    assert_eq!(live.invoke("tick-once", &[])?, Some(true.into()));
    aot.set_rate(30);
    live.set("rate", 30_i64.into())?;
    assert!(!aot.invoke_tick_once());
    assert_eq!(live.invoke("tick-once", &[])?, Some(false.into()));
    aot.set_rate(60);
    live.set("rate", 60_i64.into())?;
    assert!(aot.get_interrupted());
    assert!(!aot.invoke_play());
    assert_eq!(live.invoke("play", &[])?, Some(false.into()));
    compare(
        &live,
        [("interrupted", true.into()), ("playable", false.into())],
    )
}

#[test]
fn a_recorded_defense_round_transfers_between_fresh_aot_and_interpreter_instances() -> TestResult {
    let viewport = Size::new(768.0, 530.0);
    let mut native = GridDefense::new();
    native.set_automatic(false);
    let mut aot = UiDriver::headless(native, viewport);
    let instance = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    instance.set("automatic", false.into())?;
    let mut live = UiDriver::headless(instance, viewport);
    aot.update(|app| app.set_seed(2026));
    live.update(|app| app.set("seed", 2026_i64.into()).unwrap());
    aot.click("record-button");
    live.click("record-button");
    aot.update(|app| assert!(app.invoke_build(21)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build", &[21_i64.into()]).unwrap(),
            Some(true.into())
        )
    });
    aot.click("launch-button");
    live.click("launch-button");
    aot.click("step-button");
    live.click("step-button");
    let detour = aot.component().get_first_position();
    let scout_color = aot.component().get_first_color();
    assert_eq!(aot.component().get_active_seed(), 2026);
    assert_eq!(aot.component().get_recorded_ticks(), 15);
    assert_eq!(aot.component().get_route_length(), 9);
    aot.update(|app| assert!(!app.invoke_build(17)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build", &[17_i64.into()]).unwrap(),
            Some(false.into())
        )
    });
    for cell in [21_i64, 9] {
        aot.update(|app| assert!(app.invoke_build(cell)));
        live.update(|app| {
            assert_eq!(
                app.invoke("build", &[cell.into()]).unwrap(),
                Some(true.into())
            )
        });
    }
    for _ in 0..60 {
        if !aot.component().get_running() {
            break;
        }
        aot.click("step-button");
        live.click("step-button");
        check_game(aot.component(), live.component())?;
    }
    assert!(aot.component().get_won());
    aot.click("record-button");
    live.click("record-button");
    let ticks = aot.component().get_recorded_ticks();
    assert_eq!(aot.component().get_recorded_commands(), 4);
    let final_state = (
        aot.component().get_hull(),
        aot.component().get_hits(),
        aot.component().get_credits(),
        aot.component().get_salvage(),
    );

    let mut native_document = String::new();
    aot.update(|app| native_document = app.invoke_export_replay());
    let Some(Value::String(live_document)) = live.component().invoke("export-replay", &[])? else {
        return Err("expected replay text from the interpreter".into());
    };
    assert_eq!(native_document, live_document);
    assert!(native_document.starts_with("XRACK-COMMAND-TAPE/1\ngrid-defense-v1\n60\n"));
    assert!(native_document.contains("\nlaunch\nindex\n2026\n"));
    assert!((5..=15).contains(&aot.component().get_salvage()));
    for invalid in [
        native_document.replacen("TAPE/1", "TAPE/2", 1),
        native_document.replacen("grid-defense-v1", "other-scene", 1),
        native_document.replacen("\n60\n", "\n30\n", 1),
        native_document.replacen("\nbuild\nindex\n21\n", "\nbuild\nindex\n40\n", 1),
        native_document.replacen("\nbuild\n", "\nunknown\n", 1),
        native_document.replacen("\nEND", "", 1),
        format!("{native_document}\ntrailing"),
    ] {
        assert_ne!(invalid, native_document);
        aot.update(|app| assert!(!app.invoke_import_replay(invalid.clone())));
        assert_eq!(
            live.component()
                .invoke("import-replay", &[invalid.into()])?,
            Some(false.into())
        );
        check_game(aot.component(), live.component())?;
        assert!(aot.component().get_won());
        aot.update(|app| assert_eq!(app.invoke_export_replay(), native_document));
        assert_eq!(
            live.component().invoke("export-replay", &[])?,
            Some(live_document.clone().into())
        );
    }

    let mut native = GridDefense::new();
    native.set_automatic(false);
    let mut aot = UiDriver::headless(native, viewport);
    let instance = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    instance.set("automatic", false.into())?;
    let mut live = UiDriver::headless(instance, viewport);
    aot.update(|app| assert!(app.invoke_import_replay(live_document)));
    live.update(|app| {
        assert_eq!(
            app.invoke(
                "import-replay",
                &[native_document.replace('\n', "\r\n").into()]
            )
            .unwrap(),
            Some(true.into())
        );
    });
    assert_eq!(aot.component().get_tower_count(), 0);
    assert_eq!(aot.component().get_replay_tick(), 0);
    assert!(aot.node("replay-step").boolean("enabled", false));
    for index in 0..ticks {
        aot.click("replay-step");
        live.click("replay-step");
        check_game(aot.component(), live.component())?;
        if index == 14 {
            assert_eq!(aot.component().get_first_position(), detour);
            assert_eq!(aot.component().get_route_length(), 9);
            assert_eq!(aot.component().get_active_seed(), 2026);
            assert_eq!(aot.component().get_seed(), 17);
            assert_eq!(aot.component().get_first_color(), scout_color);
        }
    }
    assert!(aot.component().get_replay_error().is_empty());
    assert_eq!(aot.component().get_replay_tick(), ticks);
    assert!(aot.component().get_won());
    assert_eq!(
        (
            aot.component().get_hull(),
            aot.component().get_hits(),
            aot.component().get_credits(),
            aot.component().get_salvage(),
        ),
        final_state
    );
    assert!(!aot.node("replay-step").boolean("enabled", true));

    let legacy = native_document.replacen("\nlaunch\nindex\n2026\n", "\nlaunch\nnone\n\n", 1);
    aot.update(|app| assert!(app.invoke_import_replay(legacy.clone())));
    live.update(|app| {
        assert_eq!(
            app.invoke("import-replay", &[legacy.into()]).unwrap(),
            Some(true.into())
        );
    });
    aot.click("replay-step");
    live.click("replay-step");
    assert!(aot.component().get_running());
    assert_eq!(aot.component().get_active_seed(), 0);
    assert_eq!(aot.component().get_route_length(), 9);
    check_game(aot.component(), live.component())?;
    Ok(())
}

#[test]
fn a_versioned_tape_round_trips_all_payloads_and_join_tracks_model_edits() -> TestResult {
    let mut aot = CommandReplayProbe::new();
    let live = interpreted(
        include_str!("command-replay-probe.xr"),
        "command-replay-probe.xr",
        "CommandReplayProbe",
    )?;
    assert_eq!(aot.get_joined(), "·猫·");
    compare(&live, [("joined", Value::String("·猫·".into()))])?;
    aot.invoke_append_field();
    live.invoke("append-field", &[])?;
    assert_eq!(aot.get_joined(), "·猫··last");
    compare(&live, [("joined", Value::String("·猫··last".into()))])?;
    for (text, separator, expected) in [
        ("|猫||🙂|", "|", "·猫··🙂·"),
        ("。猫。", "。", "·猫·"),
        ("ab", "", "ab"),
        ("", "|", ""),
    ] {
        assert_eq!(
            aot.invoke_split_join(text.into(), separator.into()),
            expected
        );
        assert_eq!(
            live.invoke(
                "split-join",
                &[Value::String(text.into()), Value::String(separator.into())]
            )?,
            Some(Value::String(expected.into()))
        );
    }

    let scene = "round\r\n%0A 猫";
    aot.set_scene(scene.into());
    live.set("scene", Value::String(scene.into()))?;
    aot.invoke_record();
    aot.invoke_submit_typed();
    assert!(aot.invoke_tick_once());
    assert!(aot.invoke_submit("int".into(), i64::MIN));
    let document = aot.invoke_encode();
    assert!(document.contains("%0D%0A%250A"));
    assert!(document.contains("%00"));
    assert!(!document.contains('\0'));
    assert_eq!(
        live.invoke("decode", &[document.clone().into()])?,
        Some(true.into())
    );
    assert_eq!(live.invoke("encode", &[])?, Some(document.clone().into()));
    for invalid in [
        document.replacen("12.125", "inf", 1),
        document.replacen("line%0A", "line%Q", 1),
        document.replacen("\n0\n4\n", "\n0\n9223372036854775807\n", 1),
        document.replacen("\n1\n1\nint", "\n0\n1\nint", 1),
    ] {
        assert_ne!(invalid, document);
        assert!(!aot.invoke_decode(invalid.clone()));
        assert_eq!(
            live.invoke("decode", &[invalid.into()])?,
            Some(false.into())
        );
        assert_eq!(aot.invoke_encode(), document);
        assert_eq!(live.invoke("encode", &[])?, Some(document.clone().into()));
    }
    assert!(aot.invoke_decode(document));
    assert!(aot.invoke_play());
    assert_eq!(live.invoke("play", &[])?, Some(true.into()));
    for _ in 0..2 {
        aot.invoke_take(false);
        live.invoke("take", &[false.into()])?;
    }
    let expected = "ready:;line\n%0A:猫🙂 \r\n %25 \0 ;pixel:12.125 -0.375;world:1.125 -2.0625 0.03125;int:-9223372036854775808;";
    assert_eq!(aot.get_dispatched(), expected);
    assert_eq!(aot.get_mode(), "finished");
    assert_eq!(aot.get_tick(), 1);
    compare(
        &live,
        [
            ("dispatched", Value::String(expected.into())),
            ("mode", Value::String("finished".into())),
            ("tick", 1_i64.into()),
        ],
    )
}

#[test]
fn seeded_game_random_reproduces_draws_and_restores_each_stream() -> TestResult {
    let mut native = GameRandomProbe::new();
    let live = interpreted(
        include_str!("game-random-probe.xr"),
        "game-random-probe.xr",
        "GameRandomProbe",
    )?;
    assert_eq!(native.get_state(), 0);
    compare(
        &live,
        [
            ("state", 0_i64.into()),
            ("art-state", native.get_art_state().into()),
        ],
    )?;
    for seed in [0_i64, i64::MIN, i64::MAX, -713] {
        native.invoke_reset(seed);
        live.invoke("reset", &[seed.into()])?;
        for _ in 0..3 {
            let current = native.get_state();
            let cosmetic = native.invoke_draw_art();
            assert_eq!(live.invoke("draw-art", &[])?, Some(cosmetic.into()));
            assert_eq!(native.get_state(), current);
            let expected = native.invoke_next();
            assert_ne!(expected, cosmetic);
            assert_eq!(live.invoke("next", &[])?, Some(expected.into()));
        }
    }

    native.invoke_reset(0);
    live.invoke("reset", &[0_i64.into()])?;
    assert_eq!(native.invoke_next(), 1013904223);
    assert_eq!(live.invoke("next", &[])?, Some(1013904223_i64.into()));
    assert_eq!(native.invoke_next(), 1196435762);
    assert_eq!(live.invoke("next", &[])?, Some(1196435762_i64.into()));
    let saved = native.get_state();
    let art_state = native.get_art_state();
    let unit = native.invoke_unit();
    assert_eq!(unit, 3519870697.0 / 4294967296.0);
    assert_eq!(live.invoke("unit", &[])?, Some(unit.into()));
    assert!((0.0..1.0).contains(&unit));

    for state in [-1_i64, 4294967296, saved] {
        let expect_valid = state == saved;
        assert_eq!(native.invoke_restore(state), expect_valid);
        assert_eq!(
            live.invoke("restore", &[state.into()])?,
            Some(expect_valid.into())
        );
    }
    assert_eq!(native.get_state(), saved);
    assert_eq!(native.get_art_state(), art_state);
    compare(
        &live,
        [("state", saved.into()), ("art-state", art_state.into())],
    )?;
    assert_eq!(native.invoke_unit(), unit);
    assert_eq!(live.invoke("unit", &[])?, Some(unit.into()));

    for (count, expected) in [
        (i64::MIN, -1_i64),
        (0, -1),
        (2147483649, -1),
        (1, 0),
        (2147483648, 824799873),
    ] {
        let previous = native.get_state();
        assert_eq!(native.invoke_index(count), expected);
        assert_eq!(
            live.invoke("index", &[count.into()])?,
            Some(expected.into())
        );
        if expected < 0 {
            assert_eq!(native.get_state(), previous);
        }
    }
    compare(
        &live,
        [
            ("state", native.get_state().into()),
            ("art-state", art_state.into()),
        ],
    )
}

#[test]
fn branching_uses_only_applied_batches_and_keeps_terminal_commands() -> TestResult {
    let mut aot = CommandReplayProbe::new();
    let live = interpreted(
        include_str!("command-replay-probe.xr"),
        "command-replay-probe.xr",
        "CommandReplayProbe",
    )?;
    aot.invoke_record();
    live.invoke("record", &[])?;
    for (name, value) in [("first", 1_i64), ("later", 2)] {
        assert!(aot.invoke_submit(name.into(), value));
        assert_eq!(
            live.invoke("submit", &[Value::String(name.into()), value.into()])?,
            Some(true.into())
        );
        aot.invoke_tick_once();
        live.invoke("tick-once", &[])?;
    }
    assert!(!aot.invoke_branch());
    assert_eq!(live.invoke("branch", &[])?, Some(false.into()));
    aot.invoke_play();
    live.invoke("play", &[])?;
    aot.invoke_take(false);
    live.invoke("take", &[false.into()])?;
    aot.invoke_pause();
    live.invoke("pause", &[])?;
    assert!(aot.invoke_branch());
    assert_eq!(live.invoke("branch", &[])?, Some(true.into()));
    assert_eq!((aot.get_total(), aot.get_commands()), (1, 1));
    assert!(aot.invoke_submit("branch".into(), 3));
    assert_eq!(
        live.invoke("submit", &[Value::String("branch".into()), 3_i64.into()])?,
        Some(true.into())
    );
    aot.invoke_play();
    live.invoke("play", &[])?;
    for _ in 0..2 {
        aot.invoke_take(false);
        live.invoke("take", &[false.into()])?;
    }
    assert_eq!(aot.get_dispatched(), "first:1;first:1;branch:3;");
    assert_eq!(aot.get_mode(), "finished");
    assert!(!aot.get_simulates());
    assert!(aot.invoke_branch());
    assert_eq!(live.invoke("branch", &[])?, Some(true.into()));
    compare(
        &live,
        [
            ("dispatched", Value::String(aot.get_dispatched())),
            ("commands", 2_i64.into()),
            ("total", 1_i64.into()),
            ("mode", Value::String("recording".into())),
        ],
    )
}

#[test]
fn an_ordinary_match_saves_mid_wave_and_swaps_only_after_a_valid_restore() -> TestResult {
    let viewport = Size::new(768.0, 530.0);
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("slot.txt");
    let mut source = GridDefense::new();
    let destination = path.clone();
    source.on_store_checkpoint(move |text| {
        checkpoint_storage::write_text(&destination, &text).is_ok()
    });
    source.set_seed(2026);
    source.set_automatic(false);
    let mut source = UiDriver::headless(source, viewport);
    source.update(|app| assert!(app.invoke_build(21)));
    source.click("launch-button");
    source.click("step-button");
    let position = source.component().get_first_position();
    assert_eq!(source.component().get_recorded_ticks(), 15);
    source.update(|app| {
        assert!(app.invoke_build(21));
        assert!(app.invoke_build(9));
        assert!(app.invoke_save_slot());
    });
    let text = checkpoint_storage::read_text(&path)?;
    source.update(|app| assert_eq!(app.invoke_save_session(), text));
    assert!(text.contains("\n15\n2\nremove\n"));

    let mut next = GridDefense::new();
    next.set_automatic(false);
    let restored_ticks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _aot_listener = next
        .checkpoint_restored()
        .connect_weak(std::rc::Rc::downgrade(&restored_ticks), |ticks, tick| {
            ticks.borrow_mut().push(*tick)
        });
    let mut aot = UiDriver::headless(next, viewport);
    let instance = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    let live_ticks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = live_ticks.clone();
    let _live_listener = instance.connect("checkpoint-restored", move |args| {
        let [Value::Int(tick)] = args else {
            panic!("invalid restore payload")
        };
        record.borrow_mut().push(*tick);
    })?;
    assert!(
        instance
            .on("restore-session", std::rc::Rc::new(|_| Ok(None)))
            .is_err()
    );
    assert!(
        instance
            .invoke("checkpoint-restored", &[15_i64.into()])
            .is_err()
    );
    instance.set("automatic", false.into())?;
    let mut live = UiDriver::headless(instance, viewport);
    aot.update(|app| assert!(app.invoke_build(10)));
    live.update(|app| {
        assert_eq!(
            app.invoke("build", &[10_i64.into()]).unwrap(),
            Some(true.into())
        )
    });
    let original_revision = aot.component().get_revision();

    let impossible = text.replacen("\n0\n2\nbuild\n", "\n0\n2\nremove\n", 1);
    assert_ne!(impossible, text);
    for checkpoint in [impossible, text.clone()] {
        let invalid = checkpoint != text;
        aot.update(|app| {
            assert!(app.invoke_restore_session(checkpoint.clone()));
            assert!(app.get_restoring());
            app.invoke_advance_restore();
            if !invalid {
                app.invoke_cancel_restore();
            }
        });
        live.update(|app| {
            assert_eq!(
                app.invoke("restore-session", &[checkpoint.into()]).unwrap(),
                Some(true.into())
            );
            app.invoke("advance-restore", &[]).unwrap();
            if !invalid {
                app.invoke("cancel-restore", &[]).unwrap();
            }
        });
        assert!(!aot.component().get_restoring());
        assert!(!aot.component().get_running());
        assert_eq!(aot.component().get_revision(), original_revision);
        assert_eq!(aot.component().get_tower_count(), 1);
        assert_eq!(aot.component().get_credits(), 6);
        assert_eq!(
            aot.component().get_session_status(),
            if invalid {
                "Checkpoint rejected while rebuilding the match"
            } else {
                "Restore canceled"
            }
        );
        check_game(aot.component(), live.component())?;
    }

    // Neither rejecting a checkpoint nor cancelling its replay publishes a restore.
    assert!(restored_ticks.borrow().is_empty());
    assert!(live_ticks.borrow().is_empty());
    aot.update(|app| {
        app.on_read_checkpoint(move || checkpoint_storage::read_text(&path).unwrap());
        assert!(app.invoke_continue_slot());
    });
    live.update(|app| {
        assert_eq!(
            app.invoke("restore-session", &[text.clone().into()])
                .unwrap(),
            Some(true.into())
        );
    });
    for index in 0..=15 {
        aot.update(|app| app.invoke_advance_restore());
        live.update(|app| {
            app.invoke("advance-restore", &[]).unwrap();
        });
        if index < 15 {
            assert!(aot.component().get_restoring());
            assert!(!aot.component().get_running());
            assert_eq!(aot.component().get_revision(), original_revision);
        }
        check_game(aot.component(), live.component())?;
    }
    assert!(!aot.component().get_restoring());
    assert!(!aot.component().get_automatic());
    assert_eq!(*restored_ticks.borrow(), [15]);
    assert_eq!(*live_ticks.borrow(), [15]);
    assert!(aot.component().get_running());
    assert_eq!(aot.component().get_first_position(), position);
    assert_eq!(
        aot.component().get_first_color(),
        source.component().get_first_color()
    );
    assert_eq!(aot.component().get_active_seed(), 2026);
    assert_eq!(aot.component().get_recorded_commands(), 4);
    assert_eq!(aot.component().get_tower_count(), 1);
    assert_eq!(aot.component().get_recorded_ticks(), 15);
    aot.update(|app| assert_eq!(app.invoke_save_session(), text));

    for _ in 0..60 {
        if !source.component().get_running() {
            break;
        }
        source.click("step-button");
        aot.click("step-button");
        live.click("step-button");
        check_game(aot.component(), live.component())?;
        assert_eq!(
            aot.component().get_first_position(),
            source.component().get_first_position()
        );
        assert_eq!(
            aot.component().get_salvage(),
            source.component().get_salvage()
        );
    }
    assert!(aot.component().get_won());
    assert_eq!(aot.component().get_hits(), 5);
    assert!(aot.component().get_recorded_ticks() > 15);
    aot.update(|app| {
        let text = app.invoke_save_session();
        assert_eq!(
            live.component().invoke("save-session", &[]).unwrap(),
            Some(text.into())
        );
    });
    Ok(())
}

#[test]
fn tile_level_documents_normalize_valid_maps_and_check_the_whole_grid() -> TestResult {
    let mut aot = TileLevelProbe::new();
    let live = interpreted(
        include_str!("tile-level-probe.xr"),
        "tile-level-probe.xr",
        "TileLevelProbe",
    )?;
    for (text, issue, encoded, columns, count) in [
        ("", "empty", "", 0_i64, 0_i64),
        ("S .\nG", "shape", "", 0, 0),
        ("S ? G", "unknown-tile", "", 0, 0),
        ("S S G", "entrance", "", 0, 0),
        ("S G G", "exit", "", 0, 0),
        (". . G", "entrance", "", 0, 0),
        ("S . .", "exit", "", 0, 0),
        ("S # G", "unreachable", "", 0, 0),
        (
            "\r\n S\t.  # \r\n # . G \r\n",
            "valid",
            "S . #\n# . G",
            3,
            6,
        ),
    ] {
        assert_eq!(aot.invoke_parse(text.into()), issue);
        assert_eq!(aot.get_encoded(), encoded);
        assert_eq!(
            live.invoke("parse", &[Value::String(text.into())])?,
            Some(Value::String(issue.into()))
        );
        compare(
            &live,
            [
                ("encoded", Value::String(encoded.into())),
                ("columns", columns.into()),
                ("cells", count.into()),
            ],
        )?;
    }
    assert_eq!((aot.get_entrance(), aot.get_exit()), (0, 5));
    aot.set_require_route(false);
    live.set("require-route", false.into())?;
    assert_eq!(aot.invoke_parse("S # G".into()), "valid");
    assert_eq!(
        live.invoke("parse", &[Value::String("S # G".into())])?,
        Some(Value::String("valid".into()))
    );
    assert_eq!(aot.get_encoded(), "S # G");
    compare(&live, [("encoded", Value::String("S # G".into()))])?;
    aot.set_capacity(2);
    live.set("capacity", 2_i64.into())?;
    assert_eq!(aot.invoke_parse("S . G".into()), "too-large");
    assert_eq!(
        live.invoke("parse", &[Value::String("S . G".into())])?,
        Some(Value::String("too-large".into()))
    );
    compare(&live, [("cells", 0_i64.into())])
}

#[test]
fn an_authored_map_travels_with_a_replay_and_a_continue_checkpoint() -> TestResult {
    let map = "# # # # # # # #\n. . . # . . . .\nS . . . . # . G\n. . . # . . . .\n# # # # # # # #";
    let blocked =
        "# # # # # # # #\n. . . # . . . .\nS . . # . # . G\n. . . # . . . .\n# # # # # # # #";
    let mut native = GridDefense::new();
    native.set_automatic(false);
    native.set_seed(2026);
    let live = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    live.set("seed", 2026_i64.into())?;
    live.set("automatic", false.into())?;
    for (text, expected) in [(map, true), (blocked, false)] {
        assert_eq!(native.invoke_apply_map(text.into()), expected);
        assert_eq!(
            live.invoke("apply-map", &[Value::String(text.into())])?,
            Some(expected.into())
        );
        assert_eq!(native.invoke_current_map(), map);
        assert!(native.get_custom_map());
        assert_eq!(native.get_route_length(), 9);
        assert_eq!(
            live.invoke("current-map", &[])?,
            Some(Value::String(map.into()))
        );
        check_game(&native, &live)?;
    }
    assert_eq!(
        native.get_map_error(),
        "Open a route between S and G before applying."
    );
    for (cell, expected) in [(21_i64, false), (9, true)] {
        assert_eq!(native.invoke_build(cell), expected);
        assert_eq!(live.invoke("build", &[cell.into()])?, Some(expected.into()));
    }
    native.invoke_launch();
    live.invoke("launch", &[])?;
    for _ in 0..15 {
        native.invoke_live_tick();
        live.invoke("live-tick", &[])?;
    }
    check_game(&native, &live)?;
    let checkpoint = native.invoke_save_session();
    assert!(checkpoint.starts_with("XRACK-COMMAND-TAPE/1\ngrid-defense-v1:# # # # # # # #%0A"));
    assert_eq!(
        live.invoke("save-session", &[])?,
        Some(checkpoint.clone().into())
    );

    let fresh = interpreted(
        include_str!("grid-defense.xr"),
        "grid-defense.xr",
        "GridDefense",
    )?;
    let mut fresh_aot = GridDefense::new();
    assert!(!fresh_aot.get_custom_map());
    let broken = checkpoint.replacen("grid-defense-v1:", "grid-defense-v1:bogus-", 1);
    assert!(!fresh_aot.invoke_import_replay(broken.clone()));
    assert_eq!(
        fresh.invoke("restore-session", &[broken.into()])?,
        Some(false.into())
    );
    assert!(!fresh_aot.get_custom_map());

    assert!(fresh_aot.invoke_import_replay(checkpoint.clone()));
    assert!(fresh_aot.get_custom_map());
    assert_eq!(fresh_aot.invoke_current_map(), map);
    assert_eq!(
        fresh.invoke("restore-session", &[checkpoint.into()])?,
        Some(true.into())
    );
    compare(
        &fresh,
        [("custom-map", false.into()), ("restoring", true.into())],
    )?;
    for _ in 0..15 {
        fresh_aot.invoke_step_replay();
        fresh.invoke("advance-restore", &[])?;
    }
    assert_eq!(fresh_aot.get_replay_tick(), 15);
    assert_eq!(fresh_aot.get_first_position(), native.get_first_position());
    assert_eq!(
        fresh.get("first-position")?,
        Value::from(native.get_first_position())
    );
    assert_eq!(
        fresh.invoke("current-map", &[])?,
        Some(Value::String(map.into()))
    );
    compare(
        &fresh,
        [
            ("custom-map", true.into()),
            ("restoring", false.into()),
            ("route-length", 9_i64.into()),
            ("recorded-ticks", 15_i64.into()),
        ],
    )
}
