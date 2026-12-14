use super::{animation, audit, game, graphics, navigation, replay};
use crate::{Length, Point2D, Point3D, Vector3D, world::*};

fn command() -> GameCommand {
    GameCommand {
        name: "mark".into(),
        value: GameCommandValue::Text("晶体\n%\r\0%0A".into()),
    }
}

#[test]
fn random_and_schedule_restore_without_consuming_a_failed_operation() {
    let mut rng = game::GameRandom::new(-1, 7);
    let saved = rng.snapshot();
    assert_eq!(rng.index(0), None);
    assert!(!rng.restore(-1));
    assert_eq!(rng.snapshot(), saved);
    let next = rng.next_word();
    assert!(rng.restore(saved));
    assert_eq!(rng.next_word(), next);
    let a = game::schedule(Default::default(), 2, command(), 1, 1);
    let b = game::schedule(a.state, 2, command(), 1, 0);
    assert!(game::check_schedule(b.state.clone(), 2));
    let rejected = game::schedule(b.state.clone(), 2, command(), 1, 0);
    assert!(!rejected.ok);
    assert_eq!(rejected.state, b.state);
    let due = game::advance_schedule(b.state, 1);
    assert_eq!(
        due.fired.iter().map(|a| a.ticket).collect::<Vec<_>>(),
        [a.ticket, b.ticket]
    );
    assert_eq!(due.state.actions.len(), 1);
    assert_eq!(due.state.actions[0].due, 2);
    assert!(game::cancel(due.state, a.ticket).state.actions.is_empty());
}

#[test]
fn replay_owns_runs_and_rejects_bad_replacements_atomically() {
    use ReplayOp::*;
    let mut a = replay::GameReplay::default();
    let b = replay::GameReplay::default();
    let request = |op| InputControl {
        op,
        rate: 60,
        capacity: 5,
        ..Default::default()
    };
    a.apply(request(Record));
    for _ in 0..3 {
        let r = a.apply(request(Next));
        assert!(r.ok && r.tape.is_empty());
    }
    assert_eq!(a.snapshot()[0].ticks, 3);
    assert!(b.snapshot().is_empty());
    assert!(a.apply(request(Play)).ok);
    assert!(a.apply(request(Next)).sample.available);
    let previous = a.status().clone();
    assert!(!a.apply(request(Load)).ok);
    assert_eq!(&previous, a.status());
    assert!(a.apply(request(Pause)).ok);
    assert!(!a.apply(request(Next)).ok);
    assert!(a.apply(request(Step)).ok);
    assert_eq!(a.status().cursor, 2);
}

#[test]
fn terminal_command_has_a_boundary_and_branch_discards_only_the_future() {
    use CommandOp::*;
    let mut replay = replay::GameCommandReplay::default();
    let request = |op| CommandInput {
        op,
        context: "record".into(),
        command: command(),
        rate: 60,
        capacity: 10,
        ticks: 20,
        ..Default::default()
    };
    for op in [Record, Submit, Tick, Submit, Stop, Play] {
        assert!(replay.apply(request(op)).ok);
    }
    let tape = replay.snapshot();
    assert_eq!(replay.status().boundary, 2);
    assert!(replay.apply(request(Next)).frame.simulate);
    let terminal = replay.apply(request(Next));
    assert!(terminal.ok && !terminal.frame.simulate);
    assert_eq!(terminal.frame.commands, [command()]);
    for op in [Play, Next, Pause, Branch] {
        assert!(replay.apply(request(op)).ok);
    }
    assert_eq!(replay.status().commands, 1);
    assert_eq!(replay.snapshot().batches, &tape.batches[..1]);
    let encoded = replay::encode_tape(tape.clone(), 2048);
    assert_eq!(
        replay::decode_tape(encoded.clone(), 10, 20, 2048).tape,
        tape
    );
    assert!(!replay::decode_tape(encoded.trim_end_matches("END").into(), 10, 20, 2048).valid);
}

fn sample(tick: i64) -> ReplayAuditSample {
    let fields = vec![
        CheckpointValue::Flag(true),
        CheckpointValue::Count(i64::MIN),
        CheckpointValue::Text("line\n1".into()),
        CheckpointValue::Number(0.125),
        CheckpointValue::Position2D(Point2D::new(Length(3.), Length(-2.))),
        CheckpointValue::Position3D(Point3D::new(1., 3., -5.)),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, value)| CheckpointField {
        key: i.to_string(),
        value,
    })
    .collect();
    ReplayAuditSample { tick, fields }
}

#[test]
fn archive_rejects_malformed_lengths_values_and_wrong_boundary() {
    let checkpoint = CheckpointSnapshot {
        id: "start".into(),
        spawn: CheckpointSpawn::At3D(Point3D::default()),
        fields: sample(0).fields,
    };
    let initial = replay::encode_checkpoint(checkpoint.clone());
    assert_eq!(replay::decode_checkpoint(initial.clone()), checkpoint);
    let mut archive = GameReplayArchive {
        initial,
        tape: GameCommandTape {
            context: "run".into(),
            rate: 60,
            ticks: 1,
            batches: vec![GameCommandBatch {
                tick: 1,
                commands: vec![command()],
            }],
        },
        samples: vec![sample(0), sample(2)],
    };
    let tokens = audit::encode_archive(archive.clone(), ArchiveLimits::STANDARD);
    let doc = audit::decode_archive(tokens.clone(), ArchiveLimits::STANDARD);
    assert!(doc.valid);
    assert_eq!(doc.archive, archive);
    let tiny = ArchiveLimits {
        tokens: 1,
        ..ArchiveLimits::STANDARD
    };
    assert!(!audit::decode_archive(tokens.clone(), tiny).valid);
    let mut invalid = tokens.clone();
    invalid[1] = i64::MAX.to_string();
    assert!(!audit::decode_archive(invalid, ArchiveLimits::STANDARD).valid);
    assert!(!audit::decode_archive(tokens[1..].to_vec(), ArchiveLimits::STANDARD).valid);
    archive.samples[1].tick = 1;
    assert!(audit::encode_archive(archive.clone(), ArchiveLimits::STANDARD).is_empty());
    archive.samples[1].tick = 2;
    archive.samples[0].fields[0].value = CheckpointValue::Number(f64::NAN);
    assert!(audit::encode_archive(archive, ArchiveLimits::STANDARD).is_empty());
}

#[test]
fn audit_reports_the_first_difference_once_in_recorded_order() {
    use AuditOp::*;
    let mut audit = audit::GameReplayAudit::default();
    let request = |op, tick| AuditInput {
        op,
        tick,
        values: sample(tick).fields,
        capacity: 2,
        limit: 10,
        ..Default::default()
    };
    for (op, tick) in [
        (Record, 0),
        (Capture, 0),
        (Capture, 2),
        (Check, 0),
        (Verify, 0),
        (Verify, 1),
    ] {
        assert!(audit.apply(request(op, tick)).ok);
    }
    assert!(!audit.apply(request(Load, 0)).ok);
    assert_eq!(audit.status().matched, 1);
    let mut changed = request(Verify, 2);
    changed.values[0].value = CheckpointValue::Flag(false);
    changed.values[1].value = CheckpointValue::Count(10);
    changed.values.reverse();
    let result = audit.apply(changed.clone());
    assert!(result.diverged);
    assert_eq!(result.status.difference.key, "0");
    assert_eq!(
        result.status.difference.kind,
        ReplayDifferenceKind::ChangedField
    );
    assert!(!audit.apply(changed).diverged);
}

#[test]
fn forbidden_slots_equal_cost_ties_and_unreachable_targets() {
    let assign = |cells: [f64; 4]| {
        navigation::assign(Assignment {
            count: 2,
            costs: cells.map(|value| FormationScalar { value }).into(),
        })
    };
    assert_eq!(assign([1.; 4]), [0, 1]);
    assert_eq!(assign([0., 1., 0., -1.]), [1, 0]);
    assert!(assign([-1., 1., -1., 2.]).is_empty());
    let pose = animation::two_bone(
        Point3D::default(),
        Point3D::new(5., 0., 0.),
        1.,
        1.,
        Vector3D::default(),
    );
    assert!(pose.valid && !pose.reached);
    assert_eq!(pose.end, Point3D::new(2., 0., 0.));
    let markers = ["a", "b"]
        .map(|name| TimelineMarker {
            clip: "idle".into(),
            name: name.into(),
            position: 0.,
        })
        .into();
    let result = animation::collect_markers(MarkerInput {
        clip: "idle".into(),
        duration: 1.,
        travel: 1e9,
        looping: true,
        markers,
        remaining: 3,
        ..Default::default()
    });
    assert!(result.overflow);
    assert_eq!(
        result
            .markers
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "a"]
    );
}

#[test]
fn signed_paths_chart_thresholds_and_snapping_are_stable() {
    assert_eq!(
        graphics::rect_path(Length(1.), Length(2.), Length(-4.), Length(6.)),
        " M 1 2 h -4 v 6 h 4 Z"
    );
    assert_eq!(graphics::coordinate(Length(1e20)), "100000000000000000000");
    assert_eq!(graphics::time_step(60., 2, ChartTimeUnit::Seconds), 300.);
    assert_eq!(graphics::snap(-1.5, 1.), -2.);
    assert_eq!(graphics::snap(-1.5, 0.), -1.5);
}

#[test]
fn clip_union_includes_both_extents_and_intersection_never_inverts() {
    let rect = |x, y, w, h| CanvasClip {
        enabled: true,
        x: Length(x),
        y: Length(y),
        width: Length(w),
        height: Length(h),
    };
    let a = rect(-2., 1., 4., 5.);
    let b = rect(1., 3., 8., 4.);
    assert_eq!(
        graphics::clip(a.clone(), b.clone(), true),
        rect(-2., 1., 11., 6.)
    );
    assert_eq!(graphics::clip(a.clone(), b, false), rect(1., 3., 1., 3.));
    assert_eq!(
        graphics::clip(a, rect(8., 2., 2., 1.), false),
        rect(8., 2., 0., 1.)
    );
}
