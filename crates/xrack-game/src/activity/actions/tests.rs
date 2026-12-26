use super::*;
use xrack_ecs::Inspection;

fn pad(device: i64, buttons: i64, x: f64, y: f64) -> GamepadEvent {
    GamepadEvent {
        device,
        buttons,
        connected: true,
        left_stick: Vector3D::new(x, y, 0.),
        ..Default::default()
    }
}

#[test]
fn keyboard_alternates_touch_and_two_pads_share_one_hold() {
    let mut input = InputActions::default();
    let authored = Inspection::collect(&input).stored;
    assert!(!input.key("unbound", true));
    assert!(input.key("A", true));
    assert!(input.key("ArrowLeft", true));
    assert!(!input.held("left"));
    assert_eq!(input.consume().pressed, 1);
    assert!(input.just_pressed("left"));
    assert!(input.key("a", false));
    assert!(input.action("left", true));
    for id in [17, 300] {
        assert!(input.gamepad(pad(id, 4096, 0., 0.)));
    }
    assert!(input.key("ArrowLeft", false));
    assert!(input.action("left", false));
    assert!(input.gamepad(GamepadEvent::disconnected(17)));
    let step = input.consume();
    assert_eq!((step.pressed, step.held, step.released), (0, 1, 0));
    assert_eq!(step.movement.x, -1.);
    assert_eq!(authored, Inspection::collect(&input).stored);
    assert!(input.gamepad(GamepadEvent::disconnected(300)));
    assert_eq!(input.consume().released, 1);
    assert!(input.just_released("left"));
    assert_eq!(input.consume().released, 0);
    assert!(!input.just_released("left"));
}

#[test]
fn analog_dead_zone_preserves_magnitude_and_diagonal_is_circular() {
    let mut input = InputActions::default();
    assert!(input.gamepad(pad(1, 0, 0.1, 0.1)));
    assert_eq!(input.consume().held, 0);
    input.gamepad(pad(1, 0, 0.59, 0.));
    assert!((input.consume().movement.x - 0.5).abs() < 1e-9);
    assert!(input.held("right"));
    assert!(!input.gamepad(pad(1, 0, f64::NAN, 0.)));
    assert!(input.held("right"));
    input.key("d", true);
    input.key("s", true);
    let v = input.consume().movement;
    assert!((v.x.hypot(v.z) - 1.).abs() < 1e-9);
    assert_eq!(v.x, v.z);
    input.key("a", true);
    input.key("w", true);
    assert!((input.consume().movement.x - 0.5).abs() < 1e-9);
}

#[test]
fn suspension_discards_taps_and_rebinds_never_inherit_a_hold() {
    let mut input = InputActions::default();
    input.key(" ", true);
    input.key("Space", false);
    input.release_all();
    assert_eq!(input.consume(), GameInputFrame::default());
    input.key("d", true);
    input.consume();
    assert!(
        input
            .rebind_key("right", false, "A", BindingConflict::Reject)
            .is_err()
    );
    assert!(input.held("right"));
    input
        .rebind_key("right", false, "A", BindingConflict::Swap)
        .unwrap();
    assert_eq!(input.bindings()[0].key, "d");
    assert_eq!(input.bindings()[1].key, "a");
    input.release_all();
    assert!(!input.held("right"));
    input.consume();
    assert!(input.just_released("right"));
    input.key("A", true);
    assert_eq!(input.consume().movement.x, 1.);
}

#[test]
fn invalid_actions_and_ambiguous_controls_cannot_be_published() {
    let base = bindings::defaults();
    for field in 0..6 {
        let mut rows = base.clone();
        match field {
            0 => rows[0].name.clear(),
            1 => rows[0].alternate = "D".into(),
            2 => rows[1].button = PadButton::Left,
            3 => rows[0].direction = MovementAxis::Up,
            4 => rows[0].key = "Dead".into(),
            _ => rows[0].name = "up".into(),
        }
        assert!(InputActions::new(rows, 18).is_err());
    }
    assert!(InputActions::new(base, 96).is_err());
    let mut entries = (0..63)
        .map(|i| ActionBinding {
            name: format!("a{i}"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut input = InputActions::new(entries.clone(), 0).unwrap();
    assert!(input.action("a62", true));
    assert_eq!(input.consume().pressed, 1i64 << 62);
    entries.push(ActionBinding {
        name: "too-many".into(),
        ..Default::default()
    });
    assert!(InputActions::new(entries, 0).is_err());
}

#[test]
fn short_tap_and_repress_keep_the_final_edge_and_clear_on_the_next_step() {
    let mut world = World::new();
    let id = world.spawn((InputActions::default(),));
    let step = |world: &mut World, held: &[bool]| {
        let input = world.get_mut::<InputActions>(id).unwrap();
        for &down in held {
            assert!(input.key(" ", down));
        }
        let len = world.current_events::<ActionChanged>().len();
        sample(world);
        world.current_events::<ActionChanged>()[len..]
            .iter()
            .map(|e| {
                assert_eq!(e.actor, id);
                assert_eq!(e.name, "interact");
                e.down
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(step(&mut world, &[true, false]), [true, false]);
    assert!(
        world
            .get::<InputActions>(id)
            .unwrap()
            .just_pressed("interact")
    );
    assert!(step(&mut world, &[]).is_empty());
    assert!(
        !world
            .get::<InputActions>(id)
            .unwrap()
            .just_pressed("interact")
    );
    assert_eq!(step(&mut world, &[true]), [true]);
    assert_eq!(step(&mut world, &[false, true]), [false, true]);
}

#[test]
fn input_run_replay_is_by_name_and_never_consumes_the_next_frame_twice() -> std::io::Result<()> {
    let mut source = InputActions::default();
    let mut record = InputRecorder::new(&source, 50)?;
    assert!(record.snapshot().is_err());
    source.key("d", true);
    source.stick([0., -0.3]);
    for _ in 0..6 {
        source.consume();
        record.push(&source)?;
    }
    source.key("d", false);
    source.stick([0., 0.]);
    source.action("interact", true);
    source.action("interact", false);
    source.consume();
    record.push(&source)?;
    let doc = InputRecording::decode(&record.snapshot()?.encode()?)?;
    assert_eq!((doc.ticks(), doc.run_count()), (7, 3));
    let mut rows = source.bindings().to_vec();
    rows.reverse();
    rows[3].key = "h".into();
    let mut actor = InputActions::new(rows, 10).unwrap();
    assert!(doc.playback(&actor, 60).is_err());
    let mut replay = doc.playback(&actor, 50)?;
    for i in 0..6 {
        replay.queue(&mut actor)?;
        assert!(replay.queue(&mut actor).is_err());
        assert_eq!(replay.cursor(), i + 1);
        actor.key("a", true);
        assert_eq!(actor.pending_movement(), [1., 0.]);
        actor.consume();
        assert!(actor.held("right") && actor.held("up") && !actor.held("left"));
        assert_eq!(actor.just_pressed("right"), i == 0);
    }
    replay.queue(&mut actor)?;
    actor.consume();
    assert!(actor.just_released("up") && actor.just_released("right"));
    assert!(actor.just_pressed("interact") && actor.just_released("interact"));
    assert!(replay.finished());
    assert!(replay.queue(&mut actor).is_err());
    assert_eq!(actor.consume(), GameInputFrame::default());
    Ok(())
}

#[test]
fn action_recording_rejects_incompatible_maps_masks_axes_and_durations() -> std::io::Result<()> {
    let mut input = InputActions::default();
    let mut recorder = InputRecorder::new(&input, 50)?;
    input.key("d", true);
    input.consume();
    recorder.push(&input)?;
    let doc = recorder.snapshot()?;
    let mut rows = input.bindings().to_vec();
    rows.pop();
    let partial = InputActions::new(rows, 0).unwrap();
    assert!(doc.playback(&partial, 50).is_err());
    assert!(recorder.push(&partial).is_err());
    let mut play = doc.playback(&input, 50)?;
    let mut reordered = InputActions::default();
    reordered.bindings.reverse();
    assert!(play.queue(&mut reordered).is_err());
    assert_eq!(play.cursor(), 0);
    play.queue(&mut input)?;
    assert!(input.consume().held > 0);
    assert_eq!(input.consume().released, 2);
    let value = serde_json::to_value(&doc)?;
    for (field, x) in [
        ("held", serde_json::json!(32)),
        ("pressed", serde_json::json!(-1)),
        ("ticks", serde_json::json!(0)),
        ("ticks", serde_json::json!(36001)),
        (
            "movement_bits",
            serde_json::json!([1_f64.to_bits(), 1_f64.to_bits()]),
        ),
        ("look_bits", serde_json::json!([f64::NAN.to_bits(), 0])),
    ] {
        let mut bad = value.clone();
        bad["runs"][0][field] = x;
        assert!(InputRecording::decode(&serde_json::to_vec(&bad)?).is_err());
    }
    Ok(())
}

#[test]
fn analog_recording_round_trips_both_sticks_bit_for_bit() -> std::io::Result<()> {
    let mut input = InputActions::default();
    let mut source = Vec::new();
    let mut capture = InputRecorder::new(&input, 50)?;
    for i in 0..1024 {
        let angle = f64::from(i) * 0.02;
        let mut sample = pad(1, 0, 0.8 * angle.cos(), 0.59 * angle.sin());
        sample.right_stick = Vector3D::new(-0.34 * angle.sin(), angle.cos(), 0.);
        assert!(input.gamepad(sample));
        source.push(input.consume());
        capture.push(&input)?;
    }
    let saved = capture.snapshot()?.encode()?;
    let tape = InputRecording::decode(&saved)?;
    let mut play = tape.playback(&input, 50)?;
    for frame in source {
        play.queue(&mut input)?;
        assert_eq!(input.consume(), frame, "sample {}", play.cursor());
    }
    Ok(())
}

#[test]
fn indexed_steps_and_a_fork_preserve_exact_axis_bits_and_split_a_remapped_hold()
-> std::io::Result<()> {
    let mut data = InputActions::default();
    let mut recorder = InputRecorder::new(&data, 50)?;
    for tick in 1..=31 {
        if tick == 5 {
            data.stick([0.23, -0.19]);
            data.action("interact", true);
        }
        if tick == 28 {
            data.stick([0., 0.]);
            data.action("interact", false);
        }
        data.consume();
        recorder.push(&data)?;
    }
    let source = recorder.snapshot()?;
    let bytes = source.encode()?;
    assert_eq!(source.change_ticks().collect::<Vec<_>>(), [5, 28]);
    assert!(source.frame_at(0).is_none() && source.frame_at(32).is_none());
    assert_ne!(source.frame_at(5).unwrap().pressed, 0);
    assert_eq!(source.frame_at(10), source.frame_at(27));
    assert_ne!(source.frame_at(28).unwrap().released, 0);
    assert_eq!(source.encode()?, bytes);
    let mut actions = data.bindings().to_vec();
    actions.reverse();
    let mut alternate = InputActions::new(actions, 0).unwrap();
    let mut play = source.playback(&alternate, 50)?;
    for _ in 1..=17 {
        play.queue(&mut alternate)?;
        assert!(play.fork_recording(&alternate).is_err());
        alternate.consume();
    }
    let mut branch = play.fork_recording(&alternate)?;
    assert_eq!(branch.ticks(), 17);
    assert_eq!(branch.run_count(), 3);
    alternate.release_all();
    assert!(alternate.action("left", true));
    alternate.consume();
    branch.push(&alternate)?;
    let next = branch.snapshot()?;
    assert_eq!(next.ticks(), 18);
    assert_eq!(next.change_ticks().collect::<Vec<_>>(), [5, 18]);
    assert_eq!(
        next.frame_at(17).unwrap().movement,
        source.frame_at(17).unwrap().movement
    );
    let mut resumed = next.playback(&data, 50)?;
    for t in 1..=17 {
        resumed.queue(&mut data)?;
        assert_eq!(data.consume(), source.frame_at(t).unwrap());
    }
    resumed.queue(&mut data)?;
    data.consume();
    assert!(data.held("left") && data.just_released("interact"));
    assert!(!data.held("right"));
    assert_eq!(play.cursor(), 17);
    play.queue(&mut alternate)?;
    alternate.consume();
    assert!(alternate.held("interact") && !alternate.held("left"));
    assert_eq!(source.encode()?, bytes);
    assert!(resumed.fork_recording(&data).is_err());
    Ok(())
}

#[test]
fn remote_samples_are_atomic_scoped_and_have_independent_release() {
    let mut input = InputActions::default();
    let allowed = ["right".to_owned(), "interact".to_owned()];
    assert!(input.action("interact", true));
    assert!(input.remote(&allowed, &["interact".to_owned()], [0.8, 0.]));
    let frame = input.consume();
    assert!(input.held("interact") && input.held("right"));
    assert!((frame.movement.x - 0.8).abs() < 1e-9);
    for (held, stick) in [
        (vec!["left".into()], [0., 0.]),
        (vec!["right".into(), "right".into()], [0., 0.]),
        (vec![], [-0.2, 0.]),
        (vec![], [0., 1.]),
        (vec![], [2., 0.]),
        (vec![], [f64::NAN, 0.]),
    ] {
        assert!(!input.remote(&allowed, &held, stick));
        let current = input.consume();
        assert_eq!(current.held, frame.held);
        assert_eq!(current.released, 0);
    }
    input.release_remote();
    input.consume();
    assert!(input.just_released("right"));
    assert!(input.held("interact"));
    input.release_remote();
    assert_eq!(input.consume().released, 0);
}

#[test]
fn named_axes_use_committed_samples_and_preserve_fractional_sticks() -> std::io::Result<()> {
    let mut a = InputActions::default();
    let movement = |input: &InputActions| input.vector("left", "right", "up", "down");
    assert!(a.key("d", true));
    assert_eq!(movement(&a), [0.; 2]);
    a.consume();
    assert_eq!(a.axis("left", "right"), 1.);
    assert!(a.key("a", true));
    a.consume();
    assert_eq!(movement(&a), [0.; 2]);
    a.release_all();
    a.consume();
    a.gamepad(pad(1, 0, 0.05, 0.));
    a.consume();
    assert_eq!(movement(&a), [0.; 2]);
    a.gamepad(pad(1, 0, 0.3, -0.4));
    let sample = a.consume();
    assert!(sample.movement.x > 0. && sample.movement.x < 1.);
    assert_eq!(movement(&a), [sample.movement.x, sample.movement.z]);
    assert_eq!(a.strength("up"), -sample.movement.z);
    assert_eq!(a.strength("unknown"), 0.);
    let mut recorder = InputRecorder::new(&a, 50)?;
    recorder.push(&a)?;
    let mut b = InputActions::default();
    let mut player = recorder.snapshot()?.playback(&b, 50)?;
    player.queue(&mut b)?;
    b.consume();
    assert_eq!(movement(&a), movement(&b));
    b.release_all();
    b.action("interact", true);
    b.action("right", true);
    b.consume();
    let [x, z] = b.vector("left", "right", "up", "interact");
    assert_eq!(x, z);
    assert!((x.hypot(z) - 1.).abs() < 1e-12);
    Ok(())
}
