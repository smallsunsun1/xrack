use drift_yard_ui::{DriftContactProbe, DriftScheduleProbe, DriftYard};
use std::{path::PathBuf, process::Command, time::Duration};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{
    ComponentExt, EventResult, GamepadEvent, KeyEvent, PhysicsWorld3D, RecordList, Value, Vector3D,
};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Both {
    native: UiDriver<DriftYard>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("drift-yard.xr"),
            "examples/beacon-relay/drift-yard.xr",
            Default::default(),
        )?;
        let live = Program::from_module(&preview.module)?.create("DriftYard")?;
        let size = Size::new(768.0, 572.0);
        Ok(Self {
            native: UiDriver::headless(DriftYard::new(), size),
            live: UiDriver::headless(live, size),
        })
    }

    fn live_rows(&self, name: &str) -> TestResult<RecordList> {
        let Value::RecordList(rows) = self.live.component().get(name)? else {
            return Err("missing interpreted pose model".into());
        };
        Ok(rows)
    }

    fn live_world(&self, name: &str) -> TestResult<PhysicsWorld3D> {
        let Value::PhysicsWorld3D(world) = self.live.component().get(name)? else {
            return Err("missing interpreted physics world".into());
        };
        Ok(world)
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, value) in [
            ("clock", native.get_clock().into()),
            ("planar-hits", native.get_planar_hits().into()),
            ("spatial-hits", native.get_spatial_hits().into()),
            ("active-count", native.get_active_count().into()),
            ("planar-body", native.get_planar_body().into()),
            ("spatial-body", native.get_spatial_body().into()),
            ("checkpoint-ready", native.get_checkpoint_ready().into()),
            ("replay-status", Value::String(native.get_replay_status())),
            ("replay-cursor", native.get_replay_cursor().into()),
            ("replay-boundary", native.get_replay_boundary().into()),
            ("replay-end", native.get_replay_end().into()),
            ("pending-launches", native.get_pending_launches().into()),
            ("next-launch-tick", native.get_next_launch_tick().into()),
            ("running", native.get_running().into()),
            ("input-source", Value::String(native.get_input_source())),
            ("message", Value::String(native.get_message())),
        ] {
            assert_eq!(live.get(name)?, value, "{name}");
        }
        for (name, model) in [
            ("planar-poses", native.get_planar_poses()),
            ("spatial-poses", native.get_spatial_poses()),
        ] {
            let rows = self.live_rows(name)?;
            assert_eq!(rows.model().len(), model.len());
            for (index, row) in model.into_iter().enumerate() {
                let actual = rows.model().row_at(index as i64).ok_or("missing pose")?;
                for (field, value) in [
                    ("slot", row.slot.into()),
                    ("ticket", row.ticket.into()),
                    ("active", row.active.into()),
                    ("center", row.center.into()),
                    ("position", row.position.into()),
                    ("orientation", row.orientation.into()),
                ] {
                    assert_eq!(
                        actual.field(field),
                        Some(&value),
                        "{name} row {index}: {field}"
                    );
                }
            }
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn click(&mut self, target: &str) -> TestResult {
        self.native.click(target);
        self.live.click(target);
        self.check()
    }

    fn advance(&mut self, ticks: i64) -> TestResult {
        self.native.update(|app| app.invoke_advance(ticks));
        self.live.component().invoke("advance", &[ticks.into()])?;
        self.check()
    }

    fn import_replay(&mut self, tokens: Vec<String>, accepted: bool) -> TestResult {
        self.native
            .update(|app| assert_eq!(app.invoke_import_replay(tokens.clone()), accepted));
        let mut result = None;
        self.live
            .update(|app| result = Some(app.invoke("import-replay", &[Value::StringList(tokens)])));
        assert_eq!(
            result.ok_or("interpreter did not run the import")??,
            Some(accepted.into())
        );
        self.check()
    }

    fn export_replay(&mut self) -> TestResult<Vec<String>> {
        let mut tokens = Vec::new();
        self.native
            .update(|app| tokens = app.invoke_export_replay());
        assert!(!tokens.is_empty());
        assert_eq!(
            self.live.component().invoke("export-replay", &[])?,
            Some(Value::StringList(tokens.clone()))
        );
        Ok(tokens)
    }

    fn seek(&mut self, target: i64, accepted: bool) -> TestResult {
        self.native
            .update(|app| assert_eq!(app.invoke_seek_replay(target), accepted));
        self.live.update(|app| {
            assert!(matches!(app.invoke("seek-replay", &[target.into()]),
                Ok(Some(value)) if value == accepted.into()));
        });
        self.check()
    }

    fn velocities(&self) -> [Vector3D; 2] {
        let app = self.native.component();
        [
            app.get_planar_world().velocity(app.get_planar_body()),
            app.get_spatial_world().velocity(app.get_spatial_body()),
        ]
    }

    fn key(&mut self, key: &str, pressed: bool, expected: EventResult) -> TestResult {
        let event = KeyEvent {
            key: key.to_owned(),
            ..Default::default()
        };
        assert_eq!(self.native.dispatch_focus_key(&event, pressed), expected);
        assert_eq!(self.live.dispatch_focus_key(&event, pressed), expected);
        self.check()
    }

    fn gamepad(&mut self, event: GamepadEvent) -> TestResult {
        self.native.update(|app| app.gamepad_changed(event));
        self.live.update(|app| app.gamepad_changed(event));
        self.check()
    }

    fn frames(&mut self, count: usize) -> TestResult {
        for _ in 0..count {
            let elapsed = Duration::from_millis(17);
            self.native.advance_frame(elapsed);
            self.live.advance_frame(elapsed);
            self.check()?;
        }
        Ok(())
    }
}

#[test]
fn realtime_steering_records_keyboard_and_gamepad_without_leaking_input_into_replay() -> TestResult
{
    let mut both = Both::open()?;
    both.click("record-button")?;
    both.click("run-button")?;
    both.key("l", true, EventResult::Accept)?;
    both.key("l", false, EventResult::Accept)?;
    both.key("d", true, EventResult::Accept)?;
    both.frames(8)?;
    let ui = both.native.component();
    assert_eq!(
        ui.get_active_count(),
        1,
        "a tap between steps must launch once"
    );
    assert_eq!(ui.get_input_source(), "keyboard");
    let before = ui.get_planar_world().velocity(ui.get_planar_body()).x;
    assert!(before > 1.3);

    both.key("d", false, EventResult::Accept)?;
    let pad = GamepadEvent {
        connected: true,
        left_stick: Vector3D::new(-0.8, 0.6, 0.0),
        ..GamepadEvent::disconnected(7)
    };
    both.gamepad(pad)?;
    both.frames(8)?;
    let ui = both.native.component();
    let planar_velocity = ui.get_planar_world().velocity(ui.get_planar_body());
    let spatial_velocity = ui.get_spatial_world().velocity(ui.get_spatial_body());
    assert!(planar_velocity.x < before);
    assert!(planar_velocity.y > 0.0 && planar_velocity.z == 0.0);
    assert!(spatial_velocity.z > 0.0 && spatial_velocity.y == 0.0);

    both.gamepad(GamepadEvent::disconnected(7))?;
    both.click("run-button")?;
    let end = both.native.component().get_clock();
    both.frames(3)?;
    assert_eq!(both.native.component().get_clock(), end);
    both.click("record-button")?;
    let ui = both.native.component();
    let expected = [
        ui.get_planar_world().position(ui.get_planar_body()),
        ui.get_spatial_world().position(ui.get_spatial_body()),
    ];

    both.click("replay-button")?;
    assert_eq!(both.native.component().get_clock(), 0);
    both.click("run-button")?;
    both.key("l", true, EventResult::Reject)?;
    both.gamepad(pad)?;
    both.gamepad(GamepadEvent { buttons: 1, ..pad })?;
    both.gamepad(pad)?;
    both.frames(60)?;
    let ui = both.native.component();
    assert!(!ui.get_running());
    assert_eq!(ui.get_replay_status(), "Replay matched");
    assert_eq!(ui.get_clock(), end);
    assert_eq!(ui.get_active_count(), 1);
    assert_eq!(
        [
            ui.get_planar_world().position(ui.get_planar_body()),
            ui.get_spatial_world().position(ui.get_spatial_body())
        ],
        expected
    );
    assert_eq!(
        ui.get_planar_world().velocity(ui.get_planar_body()),
        planar_velocity
    );
    assert_eq!(
        ui.get_spatial_world().velocity(ui.get_spatial_body()),
        spatial_velocity
    );

    both.click("live-button")?;
    both.click("run-button")?;
    both.frames(3)?;
    assert_eq!(
        both.native.component().get_active_count(),
        1,
        "replay-era button edges must not leak back into live play"
    );
    both.gamepad(GamepadEvent { buttons: 1, ..pad })?;
    both.gamepad(pad)?;
    both.frames(3)?;
    assert_eq!(both.native.component().get_active_count(), 2);
    Ok(())
}

#[test]
fn pooled_bodies_retain_momentum_and_render_rows_when_another_puck_spawns() -> TestResult {
    let mut both = Both::open()?;
    both.click("launch-button")?;
    let native = both.native.component();
    let worlds = [native.get_planar_world(), native.get_spatial_world()];
    let handles = [native.get_planar_body(), native.get_spatial_body()];
    let planar_rows = native.model_planar_poses();
    let live_planar = both.live_rows("planar-poses")?;
    let native_key = planar_rows.row_key(0);
    let live_key = live_planar.model().row_key(0);
    assert!(native_key.is_some() && live_key.is_some());
    let start = worlds[0].position(handles[0]).x;
    both.click("step-button")?;
    let before = [
        (
            worlds[0].position(handles[0]),
            worlds[0].velocity(handles[0]),
        ),
        (
            worlds[1].position(handles[1]),
            worlds[1].velocity(handles[1]),
        ),
    ];
    assert!(before[0].0.x > start + 0.4);
    both.click("launch-button")?;
    for ((world, handle), (position, velocity)) in worlds.iter().zip(handles).zip(before) {
        assert_eq!(world.position(handle), position);
        assert_eq!(world.velocity(handle), velocity);
    }
    both.advance(130)?;
    let live_worlds = [
        both.live_world("planar-world")?,
        both.live_world("spatial-world")?,
    ];
    for ((world, live), handle) in worlds.iter().zip(live_worlds).zip(handles) {
        assert!(
            world.velocity(handle).x < -0.2,
            "puck did not bounce off the wall"
        );
        assert_eq!(live.position(handle), world.position(handle));
        assert_eq!(live.velocity(handle), world.velocity(handle));
    }
    assert_eq!(planar_rows.row_key(0), native_key);
    assert_eq!(live_planar.model().row_key(0), live_key);
    assert!(both.native.component().get_planar_hits() >= 1);
    assert!(both.native.component().get_spatial_hits() >= 1);
    Ok(())
}

#[test]
fn contact_batches_preserve_bounces_and_skip_events_for_a_recycled_slot() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("drift-yard.xr"),
        "examples/beacon-relay/drift-yard.xr",
        Default::default(),
    )?;
    let program = Program::from_module(&preview.module)?;
    for (replace, count, expected, ticket) in [
        (false, 4, "0.1:in;0.1:out;1.2:in;1.2:out;", 2),
        (true, 2, "0.1:in;0.1:out;", 3),
    ] {
        let live = program.create("DriftContactProbe")?;
        let mut native = DriftContactProbe::new();
        assert_eq!(native.invoke_bounce(replace), count);
        assert_eq!(
            live.invoke("bounce", &[replace.into()])?,
            Some(count.into())
        );
        assert_eq!(native.get_events(), expected);
        assert_eq!(live.get("events")?, expected.to_owned().into());
        assert_eq!(native.get_second_ticket(), ticket);
        assert_eq!(live.get("second-ticket")?, ticket.into());
        assert_eq!(native.invoke_deliver_again(), 0);
        assert_eq!(live.invoke("deliver-again", &[])?, Some(0_i64.into()));
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn checkpoint_reconstructs_pucks_then_restores_their_live_motion() -> TestResult {
    let mut both = Both::open()?;
    both.click("launch-button")?;
    let native = both.native.component();
    let worlds = [native.get_planar_world(), native.get_spatial_world()];
    let interpreted = [
        both.live_world("planar-world")?,
        both.live_world("spatial-world")?,
    ];
    let old = [native.get_planar_body(), native.get_spatial_body()];
    for ((world, live), body) in worlds.iter().zip(&interpreted).zip(old) {
        for target in [world, live] {
            assert!(target.set_linear_velocity(body, Vector3D::new(0.6, 0.0, 0.3)));
            assert!(target.set_angular_velocity(body, Vector3D::new(1.0, 2.0, 3.0)));
        }
    }
    assert_eq!(worlds[0].velocity(old[0]).z, 0.0);
    assert_eq!(
        worlds[0].angular_velocity(old[0]),
        Vector3D::new(0.0, 0.0, 3.0)
    );
    assert!(worlds[1].velocity(old[1]).z > 0.2);
    both.advance(18)?;
    both.click("save-button")?;
    let motion = [0, 1].map(|index| {
        let world = &worlds[index];
        let body = old[index];
        (
            world.position(body),
            world.orientation(body),
            world.velocity(body),
            world.angular_velocity(body),
        )
    });
    both.advance(24)?;
    both.click("clear-button")?;
    for (world, body) in worlds.iter().zip(old) {
        assert!(!world.is_dynamic(body));
    }
    both.click("restore-button")?;
    let native = both.native.component();
    assert_eq!(native.get_clock(), 18);
    let current = [native.get_planar_body(), native.get_spatial_body()];
    for (index, body) in current.into_iter().enumerate() {
        let (position, orientation, velocity, angular) = motion[index];
        assert!(body > old[index]);
        for world in [&worlds[index], &interpreted[index]] {
            assert_eq!(world.position(body), position);
            assert_eq!(world.velocity(body), velocity);
            assert_eq!(world.angular_velocity(body), angular);
            let current = world.orientation(body).components();
            assert!(
                current
                    .into_iter()
                    .zip(orientation.components())
                    .all(|(a, b)| (a - b).abs() < 1e-6)
            );
        }
    }
    both.advance(1)?;
    assert!(worlds[0].position(current[0]).x > motion[0].0.x);
    assert_eq!(worlds[0].position(current[0]).z, 0.0);
    assert!(worlds[1].position(current[1]).z > motion[1].0.z);
    Ok(())
}

#[test]
fn expiry_retires_bodies_and_hides_pose_rows() -> TestResult {
    let mut both = Both::open()?;
    both.native.update(|app| assert!(app.invoke_launch(2)));
    assert_eq!(
        both.live.component().invoke("launch", &[2_i64.into()])?,
        Some(true.into())
    );
    both.check()?;
    let native = both.native.component();
    let worlds = [native.get_planar_world(), native.get_spatial_world()];
    let bodies = [native.get_planar_body(), native.get_spatial_body()];
    both.advance(1)?;
    assert_eq!(both.native.component().get_active_count(), 1);
    both.advance(1)?;
    assert_eq!(both.native.component().get_active_count(), 0);
    assert!(
        !both
            .native
            .component()
            .get_planar_poses()
            .into_iter()
            .any(|row| row.active)
    );
    assert!(
        !both
            .native
            .component()
            .get_spatial_poses()
            .into_iter()
            .any(|row| row.active)
    );
    for (world, body) in worlds.into_iter().zip(bodies) {
        assert!(!world.is_dynamic(body));
    }
    Ok(())
}

#[test]
fn physics_replay_recreates_commands_and_the_terminal_push_from_an_archive() -> TestResult {
    let mut recorded = Both::open()?;
    recorded.click("record-button")?;
    recorded.click("launch-button")?;
    recorded.click("step-button")?;
    recorded.click("push-button")?;
    recorded.click("step-button")?;
    recorded.click("push-button")?;
    recorded.click("record-button")?;
    let state = recorded.native.component();
    let positions = [
        state.get_planar_world().position(state.get_planar_body()),
        state.get_spatial_world().position(state.get_spatial_body()),
    ];
    let velocities = [
        state.get_planar_world().velocity(state.get_planar_body()),
        state.get_spatial_world().velocity(state.get_spatial_body()),
    ];
    let tokens = recorded.export_replay()?;

    let mut replayed = Both::open()?;
    replayed.import_replay(tokens.clone(), true)?;
    assert_eq!(
        replayed.native.component().get_replay_status(),
        "Recording ready"
    );
    replayed.click("replay-button")?;
    assert_eq!(replayed.native.component().get_clock(), 0);
    assert_eq!(replayed.native.component().get_active_count(), 0);
    replayed.click("step-button")?;
    replayed.click("step-button")?;
    assert_eq!(replayed.native.component().get_clock(), 48);
    assert_eq!(
        replayed.native.component().get_replay_status(),
        "Replay paused"
    );
    replayed.click("step-button")?;
    let state = replayed.native.component();
    assert_eq!(state.get_replay_status(), "Replay matched");
    assert_eq!(state.get_clock(), 48);
    for ((world, handle), (position, velocity)) in [
        (state.get_planar_world(), state.get_planar_body()),
        (state.get_spatial_world(), state.get_spatial_body()),
    ]
    .into_iter()
    .zip(positions.into_iter().zip(velocities))
    {
        assert_eq!(world.position(handle), position);
        assert_eq!(world.velocity(handle), velocity);
    }

    let mut invalid = tokens.clone();
    let scene = invalid
        .iter()
        .position(|token| token == "drift-yard-1")
        .ok_or("missing checkpoint key")?;
    invalid[scene] = "different-yard".into();
    replayed.import_replay(invalid, false)?;
    assert_eq!(replayed.native.component().get_clock(), 48);
    replayed.click("replay-button")?;
    assert_eq!(replayed.native.component().get_clock(), 0);
    Ok(())
}

#[test]
fn seek_reuses_verified_state_and_branches_an_independently_replayable_run() -> TestResult {
    let mut both = Both::open()?;
    for button in [
        "record-button",
        "launch-button",
        "step-button",
        "step-button",
        "push-button",
        "record-button",
    ] {
        both.click(button)?;
    }
    let original = both.velocities();
    assert_eq!(both.native.component().get_replay_end(), 49);
    both.seek(24, true)?;
    let body = both.native.component().get_planar_body();
    let world = both.native.component().get_planar_world();
    let position = world.position(body);
    both.seek(48, true)?;
    assert_eq!(both.native.component().get_planar_body(), body);
    assert_eq!(both.native.component().get_replay_boundary(), 48);
    assert_ne!(both.velocities(), original);
    both.seek(49, true)?;
    assert_eq!(both.native.component().get_clock(), 48);
    assert_eq!(both.native.component().get_replay_cursor(), 48);
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay matched"
    );
    assert_eq!(both.velocities(), original);

    both.seek(24, true)?;
    let restored = both.native.component().get_planar_body();
    assert_ne!(restored, body);
    assert_eq!(world.position(restored), position);
    both.seek(50, false)?;
    assert_eq!(both.native.component().get_replay_boundary(), 24);
    assert_eq!(both.native.component().get_planar_body(), restored);
    let edited = Vector3D::new(5.0, 0.0, 0.0);
    assert!(world.set_linear_velocity(restored, edited));
    assert!(
        both.live_world("planar-world")?
            .set_linear_velocity(restored, edited)
    );
    both.click("branch-button")?;
    assert_eq!(both.native.component().get_replay_status(), "Replay paused");
    both.seek(24, true)?;
    assert_ne!(both.native.component().get_planar_body(), restored);

    both.click("branch-button")?;
    assert_eq!(both.native.component().get_replay_status(), "Recording");
    both.click("push-button")?;
    both.click("push-button")?;
    both.click("step-button")?;
    both.click("record-button")?;
    let branched = both.velocities();
    assert_ne!(branched, original);
    let mut replayed = Both::open()?;
    replayed.import_replay(both.export_replay()?, true)?;
    replayed.seek(48, true)?;
    assert_eq!(replayed.native.component().get_replay_end(), 48);
    assert_eq!(
        replayed.native.component().get_replay_status(),
        "Replay matched"
    );
    assert_eq!(replayed.velocities(), branched);
    Ok(())
}

#[test]
fn branching_a_terminal_command_keeps_it_once_without_advancing_physics() -> TestResult {
    let mut both = Both::open()?;
    for button in [
        "record-button",
        "launch-button",
        "step-button",
        "push-button",
        "record-button",
    ] {
        both.click(button)?;
    }
    both.seek(25, true)?;
    let velocity = both.velocities();
    both.click("branch-button")?;
    assert_eq!(both.native.component().get_replay_status(), "Recording");
    both.click("record-button")?;
    assert_eq!(both.native.component().get_replay_end(), 25);
    both.seek(25, true)?;
    assert_eq!(both.native.component().get_clock(), 24);
    assert_eq!(both.native.component().get_replay_cursor(), 24);
    assert_eq!(both.native.component().get_replay_boundary(), 25);
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay matched"
    );
    assert_eq!(both.velocities(), velocity);
    Ok(())
}

#[test]
fn fixed_tick_scheduler_replays_ordered_recurrence_and_rejects_bad_snapshots() -> TestResult {
    let preview = xrack_compiler::prepare_preview(
        include_str!("drift-yard.xr"),
        "examples/beacon-relay/drift-yard.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("DriftScheduleProbe")?;
    let mut native = DriftScheduleProbe::new();
    for (name, delay, interval, ticket) in [
        ("repeat", 1, 2, 1),
        ("one", 1, 0, 2),
        ("later", 3, 0, 3),
        ("cancel", 9, 0, 4),
        ("overflow", 9, 0, 0),
    ] {
        assert_eq!(native.invoke_queue(name.into(), delay, interval), ticket);
        assert_eq!(
            live.invoke(
                "queue",
                &[name.to_owned().into(), delay.into(), interval.into()]
            )?,
            Some(ticket.into())
        );
    }
    assert!(native.invoke_cancel(4));
    assert_eq!(live.invoke("cancel", &[4_i64.into()])?, Some(true.into()));
    native.invoke_save();
    live.invoke("save", &[])?;
    assert!(!native.invoke_reject_duplicate());
    assert_eq!(live.invoke("reject-duplicate", &[])?, Some(false.into()));
    for restore in [false, true] {
        if restore {
            assert!(native.invoke_restore());
            assert_eq!(live.invoke("restore", &[])?, Some(true.into()));
        }
        for (tick, accepted, expected) in [
            (2, false, ""),
            (1, true, "1:repeat@1;2:one@1;"),
            (1, false, "1:repeat@1;2:one@1;"),
            (2, true, "1:repeat@1;2:one@1;5:child@2;"),
            (
                3,
                true,
                "1:repeat@1;2:one@1;5:child@2;1:repeat@3;3:later@3;",
            ),
        ] {
            assert_eq!(native.invoke_step(tick), accepted);
            assert_eq!(live.invoke("step", &[tick.into()])?, Some(accepted.into()));
            assert_eq!(native.get_trace(), expected);
            assert_eq!(live.get("trace")?, expected.to_owned().into());
            assert_eq!(live.get("tick")?, native.get_tick().into());
            assert_eq!(live.get("pending")?, native.get_pending().into());
        }
        assert_eq!(native.get_pending(), 1);
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn queued_launch_survives_pause_save_seek_and_cancellation_in_a_branch() -> TestResult {
    let mut both = Both::open()?;
    both.click("queue-button")?;
    both.frames(3)?;
    assert_eq!(both.native.component().get_clock(), 0);
    assert_eq!(both.native.component().get_next_launch_tick(), 42);
    both.click("step-button")?;
    assert_eq!(both.native.component().get_pending_launches(), 1);
    assert_eq!(both.native.component().get_active_count(), 0);
    both.click("save-button")?;
    both.click("record-button")?;
    both.click("step-button")?;
    assert_eq!(both.native.component().get_active_count(), 1);
    both.click("record-button")?;
    both.seek(17, true)?;
    assert_eq!(both.native.component().get_clock(), 41);
    assert_eq!(both.native.component().get_pending_launches(), 1);
    both.seek(18, true)?;
    assert_eq!(both.native.component().get_clock(), 42);
    assert_eq!(both.native.component().get_active_count(), 1);
    both.seek(24, true)?;
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay matched"
    );

    both.seek(17, true)?;
    both.click("branch-button")?;
    both.click("cancel-launch-button")?;
    both.click("record-button")?;
    both.seek(18, true)?;
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay matched"
    );
    assert_eq!(both.native.component().get_clock(), 41);
    assert_eq!(both.native.component().get_pending_launches(), 0);
    assert_eq!(both.native.component().get_active_count(), 0);

    both.click("live-button")?;
    both.click("restore-button")?;
    assert_eq!(both.native.component().get_clock(), 24);
    assert_eq!(both.native.component().get_next_launch_tick(), 42);
    both.click("step-button")?;
    assert_eq!(both.native.component().get_active_count(), 1);
    assert_eq!(both.native.component().get_pending_launches(), 0);
    Ok(())
}

#[test]
fn a_divergence_stops_a_fixed_step_batch_at_its_first_mismatch() -> TestResult {
    let mut both = Both::open()?;
    both.click("launch-button")?;
    both.click("step-button")?;
    both.click("record-button")?;
    both.click("push-button")?;
    both.click("step-button")?;
    both.click("record-button")?;
    both.click("replay-button")?;
    let body = both.native.component().get_planar_body();
    let velocity = Vector3D::new(-5.0, 0.0, 0.0);
    assert!(
        both.native
            .component()
            .get_planar_world()
            .set_linear_velocity(body, velocity)
    );
    assert!(
        both.live_world("planar-world")?
            .set_linear_velocity(body, velocity)
    );
    both.click("step-button")?;
    assert_eq!(both.native.component().get_clock(), 25);
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay state differs."
    );
    both.click("replay-button")?;
    both.click("step-button")?;
    assert_eq!(both.native.component().get_clock(), 48);
    assert_eq!(
        both.native.component().get_replay_status(),
        "Replay matched"
    );
    Ok(())
}

#[test]
fn malformed_disk_checkpoints_leave_current_bodies_and_clock_intact() -> TestResult {
    let mut both = Both::open()?;
    both.click("launch-button")?;
    both.click("step-button")?;
    let mut tokens = None;
    both.native
        .update(|app| tokens = Some(app.invoke_save_state()));
    let tokens = tokens.ok_or("missing save tokens")?;
    assert_eq!(
        both.live.component().invoke("save-state", &[])?,
        Some(Value::StringList(tokens.clone()))
    );
    let scene_key = tokens
        .iter()
        .position(|token| token == "drift-yard-1")
        .ok_or("missing scene key")?;
    let motion = tokens
        .iter()
        .position(|token| token == "spawn-motion-1")
        .ok_or("missing motion section")?;
    let mut wrong_scene = tokens.clone();
    wrong_scene[scene_key] = "other-yard".into();
    let mut wrong_slot = tokens.clone();
    wrong_slot[motion + 1] = "9".into();
    let mut invalid_rotation = tokens.clone();
    invalid_rotation[motion + 6..motion + 10].fill("0".into());
    let mut invalid_velocity = tokens.clone();
    invalid_velocity[motion + 10] = "1e300".into();
    let mut truncated = tokens.clone();
    truncated.pop();

    both.advance(6)?;
    let native = both.native.component();
    let planar = native.get_planar_world();
    let spatial = native.get_spatial_world();
    let handles = [native.get_planar_body(), native.get_spatial_body()];
    let positions = [planar.position(handles[0]), spatial.position(handles[1])];
    for invalid in [
        wrong_scene,
        wrong_slot,
        invalid_rotation,
        invalid_velocity,
        truncated,
    ] {
        both.native
            .update(|app| assert!(!app.invoke_load_state(invalid.clone())));
        assert_eq!(
            both.live
                .component()
                .invoke("load-state", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        both.check()?;
        let native = both.native.component();
        assert_eq!(native.get_clock(), 30);
        assert_eq!(
            [native.get_planar_body(), native.get_spatial_body()],
            handles
        );
        assert_eq!(
            [planar.position(handles[0]), spatial.position(handles[1])],
            positions
        );
    }
    Ok(())
}

#[test]
fn drift_save_worker() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_DRIFT_SAVE_PATH").map(PathBuf::from) else {
        return Ok(());
    };
    let mut native = DriftYard::new();
    match std::env::var("XRACK_DRIFT_SAVE_PHASE")?.as_str() {
        "write" => {
            native.on_store_save(move |tokens| checkpoint_storage::write(&path, &tokens).is_ok());
            assert!(native.invoke_launch(28));
            native.invoke_advance(24);
            native.invoke_save_checkpoint();
            assert!(native.get_checkpoint_ready());
        }
        "read" => {
            let tokens = checkpoint_storage::read(&path)?;
            native.on_read_save(move || tokens.clone());
            assert!(native.invoke_restore_checkpoint());
            assert_eq!(native.get_clock(), 24);
            assert_eq!(native.get_active_count(), 1);
            for (world, body) in [
                (native.get_planar_world(), native.get_planar_body()),
                (native.get_spatial_world(), native.get_spatial_body()),
            ] {
                assert!(body > 0 && world.is_dynamic(body));
                assert_eq!(world.step_count(), 0);
                assert!((world.position(body).x + 0.77).abs() < 0.0001);
                assert!((world.velocity(body).x - 1.2).abs() < 0.0001);
            }
            native.invoke_advance(3);
            assert_eq!(native.get_active_count(), 1);
            native.invoke_advance(1);
            assert_eq!(native.get_clock(), 28);
            assert_eq!(native.get_active_count(), 0);
        }
        phase => return Err(format!("unknown Drift Yard save worker phase {phase}").into()),
    }
    Ok(())
}

#[test]
fn drift_checkpoint_continues_in_a_fresh_aot_process() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("drift-checkpoint.json");
    let test_executable = std::env::current_exe()?;
    for phase in ["write", "read"] {
        let result = Command::new(&test_executable)
            .args(["--exact", "drift_yard_test::drift_save_worker"])
            .env("XRACK_DRIFT_SAVE_PATH", &path)
            .env("XRACK_DRIFT_SAVE_PHASE", phase)
            .output()?;
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{phase}: {}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
    }
    Ok(())
}
