use attack_probe_ui::{AttackProbe, AttackSweepProbe};
use motion_strike_ui::MotionStrike;
use sparring_yard_ui::SparringYard;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, filename: &str, component: &str) -> TestResult<Instance> {
    let filename = format!("examples/relay-outpost/{filename}");
    let preview = xrack_compiler::prepare_preview(source, &filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &filename, None)?;
    Ok(program.create(component)?)
}

fn compare<const N: usize>(live: &Instance, values: [(&str, Value); N]) -> TestResult {
    for (name, expected) in values {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

struct Attack {
    aot: AttackProbe,
    live: Instance,
}

impl Attack {
    fn new() -> TestResult<Self> {
        Ok(Self {
            aot: AttackProbe::new(),
            live: interpreted(
                include_str!("attack-probe.xr"),
                "attack-probe.xr",
                "AttackProbe",
            )?,
        })
    }

    fn begin(&mut self, [windup, active, recovery]: [f64; 3], friendly: bool) -> TestResult<i64> {
        let ticket = self.aot.invoke_begin(windup, active, recovery, friendly);
        assert_eq!(
            self.live.invoke(
                "begin",
                &[
                    windup.into(),
                    active.into(),
                    recovery.into(),
                    friendly.into()
                ]
            )?,
            Some(ticket.into())
        );
        Ok(ticket)
    }

    fn advance(&mut self, seconds: f64, phase: &str) -> TestResult {
        self.aot.invoke_advance(seconds);
        self.live.invoke("advance", &[seconds.into()])?;
        assert_eq!(self.aot.get_phase(), phase);
        compare(
            &self.live,
            [
                ("phase", Value::String(phase.into())),
                ("ticket", self.aot.get_ticket().into()),
            ],
        )
    }

    fn submit(&mut self, ticket: i64, id: &str, team: &str, expected: &str) -> TestResult {
        assert_eq!(
            self.aot.invoke_submit(ticket, id.into(), team.into()),
            expected
        );
        assert_eq!(
            self.live.invoke(
                "submit",
                &[
                    ticket.into(),
                    Value::String(id.into()),
                    Value::String(team.into())
                ]
            )?,
            Some(Value::String(expected.into())),
        );
        compare(
            &self.live,
            [
                ("events", self.aot.get_events().into()),
                ("hit-current", self.aot.get_hit_current().into()),
                ("seen-before-event", self.aot.get_seen_before_event().into()),
                (
                    "last-target",
                    Value::String(self.aot.get_last_target().into()),
                ),
            ],
        )
    }

    fn cancel(&mut self, ticket: i64, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_cancel(ticket), expected);
        assert_eq!(
            self.live.invoke("cancel", &[ticket.into()])?,
            Some(expected.into())
        );
        Ok(())
    }

    fn begin_marked(&mut self, clip: &str, open: &str, close: &str) -> TestResult<i64> {
        let ticket = self
            .aot
            .invoke_begin_marked(clip.into(), open.into(), close.into());
        assert_eq!(
            self.live.invoke(
                "begin-marked",
                &[
                    Value::String(clip.into()),
                    Value::String(open.into()),
                    Value::String(close.into())
                ]
            )?,
            Some(ticket.into()),
        );
        Ok(ticket)
    }

    fn marker(
        &mut self,
        ticket: i64,
        clip: &str,
        name: &str,
        position: f64,
        outcome: &str,
    ) -> TestResult {
        assert_eq!(
            self.aot
                .invoke_marker(ticket, clip.into(), name.into(), position),
            outcome
        );
        assert_eq!(
            self.live.invoke(
                "marker",
                &[
                    ticket.into(),
                    Value::String(clip.into()),
                    Value::String(name.into()),
                    position.into()
                ]
            )?,
            Some(Value::String(outcome.into())),
        );
        Ok(())
    }

    fn finish(&mut self, ticket: i64, clip: &str, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_finish(ticket, clip.into()), expected);
        assert_eq!(
            self.live
                .invoke("finish", &[ticket.into(), Value::String(clip.into())])?,
            Some(expected.into()),
        );
        Ok(())
    }
}

#[test]
fn attack_window_rejects_stale_or_duplicate_contacts_and_respects_team_and_phase() -> TestResult {
    let mut attack = Attack::new()?;
    for invalid in [
        [0.1, 0.0, 0.1],
        [0.0, 0.2, -0.1],
        [f64::NAN, 0.1, 0.1],
        [f64::MAX, f64::MAX, 0.1],
        [f64::MAX, 0.1, 0.0],
    ] {
        assert_eq!(attack.begin(invalid, false)?, 0);
    }
    let ticket = attack.begin([0.125, 0.25, 0.125], false)?;
    assert!(ticket > 0);
    assert_eq!(attack.begin([0.0, 0.25, 0.0], false)?, 0);
    attack.submit(ticket, "first", "", "closed")?;
    attack.advance(f64::INFINITY, "windup")?;
    attack.advance(0.125, "active")?;
    attack.submit(ticket, "", "", "invalid")?;
    attack.submit(ticket, "blade", "orange", "self")?;
    attack.submit(ticket, "wing", "blue", "friendly")?;
    attack.submit(ticket, "first", "", "accepted")?;
    assert!(attack.aot.get_hit_current());
    assert!(attack.aot.get_seen_before_event());
    attack.submit(ticket, "first", "orange", "duplicate")?;
    attack.submit(ticket, "second", "orange", "accepted")?;
    assert_eq!(attack.aot.get_events(), 2);
    attack.advance(0.25, "recovery")?;
    attack.submit(ticket, "third", "orange", "closed")?;
    attack.advance(0.125, "idle")?;
    attack.submit(ticket, "third", "orange", "stale")?;

    let next = attack.begin([0.0, 0.25, 0.0], true)?;
    assert!(next > ticket);
    attack.cancel(ticket, false)?;
    attack.submit(ticket, "first", "", "stale")?;
    attack.submit(next, "blade", "blue", "self")?;
    attack.submit(next, "wing", "blue", "accepted")?;
    attack.submit(next, "first", "", "accepted")?;
    attack.cancel(next, true)?;
    attack.submit(next, "second", "orange", "stale")?;
    assert_eq!(attack.aot.get_events(), 4);
    Ok(())
}

#[test]
fn marked_attacks_follow_the_selected_clip_and_never_reopen_after_close() -> TestResult {
    let mut attack = Attack::new()?;
    assert_eq!(attack.begin_marked("swing", "same", "same")?, 0);
    assert_eq!(attack.begin_marked("", "open", "close")?, 0);

    let ticket = attack.begin_marked("swing", "open", "close")?;
    assert!(ticket > 0);
    attack.advance(100.0, "windup")?;
    attack.marker(ticket, "other", "open", 1.0, "ignored")?;
    attack.marker(ticket, "swing", "open", f64::NAN, "ignored")?;
    attack.marker(ticket, "swing", "open", -1.0, "ignored")?;
    attack.submit(ticket, "dummy", "orange", "closed")?;
    attack.marker(ticket, "swing", "open", 2.0, "opened")?;
    attack.marker(ticket, "swing", "open", 2.0, "ignored")?;
    attack.marker(ticket, "swing", "close", 1.0, "ignored")?;
    attack.advance(10.0, "active")?;
    attack.submit(ticket, "dummy", "orange", "accepted")?;
    attack.marker(ticket, "swing", "close", 3.0, "closed")?;
    attack.marker(ticket, "swing", "open", 4.0, "ignored")?;
    attack.advance(1.0, "recovery")?;
    attack.finish(ticket, "other", false)?;
    attack.finish(ticket, "swing", true)?;

    let next = attack.begin_marked("swing", "open", "close")?;
    assert!(next > ticket);
    attack.marker(ticket, "swing", "open", 2.0, "ignored")?;
    attack.finish(ticket, "swing", false)?;
    attack.marker(next, "swing", "close", 1.0, "closed")?;
    attack.marker(next, "swing", "open", 2.0, "ignored")?;
    attack.submit(next, "dummy", "orange", "closed")?;
    attack.cancel(next, true)?;

    let missing_close = attack.begin_marked("swing", "open", "close")?;
    attack.marker(missing_close, "swing", "open", 2.0, "opened")?;
    attack.finish(missing_close, "swing", true)?;
    attack.advance(0.0, "idle")?;
    attack.submit(missing_close, "other", "orange", "stale")?;
    Ok(())
}

#[test]
fn a_sweep_routes_collider_aliases_once_and_latches_cover_for_the_active_ticket() -> TestResult {
    let mut attack = Attack::new()?;
    let ticket = attack.begin([0.0, 1.0, 0.0], false)?;
    for (id, blocker, after, hits, events, blocked_by) in [
        (ticket + 1, 99, false, 0, 0, 0),
        (ticket, 99, false, 1, 1, 99),
        (ticket, 0, true, 0, 1, 99),
    ] {
        assert_eq!(attack.aot.invoke_submit_sweep(id, blocker, after), hits);
        assert_eq!(
            attack
                .live
                .invoke("submit-sweep", &[id.into(), blocker.into(), after.into()])?,
            Some(hits.into())
        );
        assert_eq!(attack.aot.get_events(), events);
        assert_eq!(attack.aot.get_blocked_by(), blocked_by);
        compare(
            &attack.live,
            [
                ("events", events.into()),
                ("blocked-by", blocked_by.into()),
                ("last-target", attack.aot.get_last_target().into()),
            ],
        )?;
    }
    assert_eq!(attack.aot.get_last_target(), "port");
    attack.cancel(ticket, true)?;
    let next = attack.begin([0.0, 1.0, 0.0], false)?;
    assert_eq!(attack.aot.invoke_submit_sweep(next, 0, true), 1);
    assert_eq!(
        attack
            .live
            .invoke("submit-sweep", &[next.into(), 0_i64.into(), true.into()])?,
        Some(1_i64.into())
    );
    assert_eq!(attack.aot.get_last_target(), "starboard");
    compare(
        &attack.live,
        [
            ("last-target", "starboard".to_owned().into()),
            ("blocked-by", 0_i64.into()),
        ],
    )
}

#[test]
fn shape_sweep_respects_travel_order_and_solid_cover_wins_at_equal_distance() -> TestResult {
    let mut aot = AttackSweepProbe::new();
    let live = interpreted(
        include_str!("attack-probe.xr"),
        "attack-probe.xr",
        "AttackSweepProbe",
    )?;
    for (start, finish, ignore_near, sensors, contacts, blocked, fraction) in [
        (0.0, 4.0, false, true, "near;", true, 0.465),
        (4.0, 0.0, false, true, "far;", true, 0.465),
        (1.0, 1.0, false, true, "near;", false, 1.0),
        (2.0, 2.0, false, true, "", true, 0.0),
        (0.0, 4.0, true, true, "", true, 0.465),
        (0.0, 4.0, false, false, "", true, 0.465),
        (f64::INFINITY, 4.0, false, true, "", false, 1.0),
    ] {
        aot.set_ignore_near(ignore_near);
        aot.set_include_sensors(sensors);
        live.set("ignore-near", ignore_near.into())?;
        live.set("include-sensors", sensors.into())?;
        aot.invoke_cast(start, finish);
        live.invoke("cast", &[start.into(), finish.into()])?;
        assert_eq!(aot.get_contacts(), contacts);
        assert_eq!(aot.get_blocked(), blocked);
        assert!((aot.get_fraction() - fraction).abs() < 0.001);
        compare(
            &live,
            [
                ("contacts", contacts.to_owned().into()),
                ("blocked", blocked.into()),
                ("fraction", aot.get_fraction().into()),
            ],
        )?;
    }
    for (angle, hit) in [(0.0, false), (90.0, true), (0.0, false)] {
        assert_eq!(aot.invoke_cast_box(angle), hit);
        assert_eq!(live.invoke("cast-box", &[angle.into()])?, Some(hit.into()));
    }
    Ok(())
}

fn check_yard(aot: &SparringYard, live: &Instance) -> TestResult {
    compare(
        live,
        [
            ("running", aot.get_running().into()),
            ("clear", aot.get_clear().into()),
            ("landed", aot.get_landed().into()),
            ("contacts-2d", aot.get_contacts_2d().into()),
            ("contacts-3d", aot.get_contacts_3d().into()),
            ("guard-hull", aot.get_guard_hull().into()),
            ("guard-shield", aot.get_guard_shield().into()),
            ("drone-hull", aot.get_drone_hull().into()),
            ("wing-hull", aot.get_wing_hull().into()),
            ("last-marker", Value::String(aot.get_last_marker().into())),
            (
                "animation-driver",
                Value::String(aot.get_animation_driver().into()),
            ),
        ],
    )
}

fn tick(aot: &mut SparringYard, live: &Instance, dt: f64) -> TestResult {
    aot.invoke_advance(dt);
    live.invoke("advance", &[dt.into()])?;
    check_yard(aot, live)
}

#[test]
fn one_strike_counts_a_target_once_across_repeated_and_multiple_collider_overlaps() -> TestResult {
    let mut aot = SparringYard::new();
    aot.set_realtime(false);
    let live = interpreted(
        include_str!("sparring-yard.xr"),
        "sparring-yard.xr",
        "SparringYard",
    )?;
    live.set("realtime", false.into())?;

    aot.invoke_strike();
    live.invoke("strike", &[])?;
    tick(&mut aot, &live, 0.125)?;
    assert_eq!(aot.get_landed(), 0);
    tick(&mut aot, &live, 0.125)?;
    assert_eq!((aot.get_contacts_2d(), aot.get_contacts_3d()), (3, 3));
    assert_eq!((aot.get_guard_hull(), aot.get_guard_shield()), (2, 0));
    assert_eq!(aot.get_last_marker(), "open");
    tick(&mut aot, &live, 0.125)?;
    assert_eq!(aot.get_landed(), 1);
    tick(&mut aot, &live, 1.0)?;
    assert_eq!(aot.get_last_marker(), "close");

    aot.invoke_step_in();
    live.invoke("step-in", &[])?;
    aot.invoke_cycle_mode();
    live.invoke("cycle-mode", &[])?;
    aot.set_playback_rate(0.5);
    live.set("playback-rate", 0.5.into())?;
    aot.invoke_strike();
    live.invoke("strike", &[])?;
    tick(&mut aot, &live, 0.25)?;
    assert_eq!(aot.get_animation_driver(), "2D");
    assert_eq!(aot.get_landed(), 1);
    tick(&mut aot, &live, 0.25)?;
    assert_eq!((aot.get_contacts_2d(), aot.get_contacts_3d()), (3, 0));
    assert_eq!(aot.get_landed(), 3);
    tick(&mut aot, &live, 2.0)?;

    aot.invoke_cycle_mode();
    live.invoke("cycle-mode", &[])?;
    aot.set_playback_rate(2.0);
    live.set("playback-rate", 2.0.into())?;
    aot.invoke_strike();
    live.invoke("strike", &[])?;
    tick(&mut aot, &live, 0.5)?;
    assert_eq!(aot.get_animation_driver(), "3D");
    assert_eq!((aot.get_contacts_2d(), aot.get_contacts_3d()), (0, 3));
    assert_eq!(aot.get_last_marker(), "close");
    assert!(!aot.get_running());
    assert_eq!(aot.get_landed(), 5);
    assert_eq!(
        (
            aot.get_guard_hull(),
            aot.get_drone_hull(),
            aot.get_wing_hull()
        ),
        (0, 0, 3)
    );
    assert!(aot.get_clear());

    aot.invoke_reset();
    live.invoke("reset", &[])?;
    check_yard(&aot, &live)?;
    assert_eq!(
        (
            aot.get_guard_hull(),
            aot.get_guard_shield(),
            aot.get_landed()
        ),
        (2, 1, 0)
    );

    aot.invoke_cycle_mode();
    live.invoke("cycle-mode", &[])?;
    aot.invoke_strike();
    live.invoke("strike", &[])?;
    tick(&mut aot, &live, 0.5)?;
    assert_eq!(aot.get_animation_driver(), "2D");
    assert_eq!(aot.get_last_marker(), "close");
    assert_eq!(
        (
            aot.get_guard_hull(),
            aot.get_guard_shield(),
            aot.get_landed()
        ),
        (2, 0, 1)
    );
    assert!(!aot.get_running());
    Ok(())
}

fn motion_drill() -> TestResult<(MotionStrike, Instance)> {
    let mut aot = MotionStrike::new();
    aot.set_realtime(false);
    let live = interpreted(
        include_str!("motion-strike.xr"),
        "motion-strike.xr",
        "MotionStrike",
    )?;
    live.set("realtime", false.into())?;
    Ok((aot, live))
}

#[test]
fn sampled_node_inherits_parent_clip_transform_and_respects_step_keys() -> TestResult {
    let (mut aot, live) = motion_drill()?;
    for (clip, time, selector, expected_x) in [
        ("Slide", 0.25, "#2", Some(0.5)),
        ("Slide", 2.0, "#2", Some(2.0)),
        ("Slide", -1.0, "#2", Some(0.0)),
        ("Step", 0.5, "#2", Some(0.0)),
        ("Step", 1.0, "#2", Some(2.0)),
        ("missing", 0.5, "#2", None),
        ("Slide", 0.5, "#999", None),
        ("Slide", f64::NAN, "#2", None),
    ] {
        let node = aot.invoke_attachment(clip.into(), time, selector.into());
        assert_eq!(
            live.invoke(
                "attachment",
                &[
                    Value::String(clip.into()),
                    time.into(),
                    Value::String(selector.into())
                ]
            )?,
            Some(Value::MeshNode3D(node.clone())),
        );
        assert_eq!(node.valid(), expected_x.is_some());
        if let Some(x) = expected_x {
            assert!((node.origin.x - x).abs() < 1e-6);
            assert!((node.origin.y - 1.6).abs() < 1e-6);
            assert!((node.axis_x.x - 0.23).abs() < 1e-6);
            assert_eq!(node.parent_index, 0);
        }
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn strike_tick(aot: &mut MotionStrike, live: &Instance, delta: f64) -> TestResult {
    aot.invoke_advance(delta);
    live.invoke("advance", &[delta.into()])?;
    compare(
        live,
        [
            ("running", aot.get_running().into()),
            ("flat-overlap", aot.get_flat_overlap().into()),
            ("depth-overlap", aot.get_depth_overlap().into()),
            ("flat-hits", aot.get_flat_hits().into()),
            ("depth-hits", aot.get_depth_hits().into()),
            ("flat-blocked", aot.get_flat_blocked().into()),
            ("depth-blocked", aot.get_depth_blocked().into()),
            ("flat-sample", aot.get_flat_sample().into()),
            ("depth-sample", aot.get_depth_sample().into()),
        ],
    )
}

#[test]
fn sweeping_from_open_to_close_hits_a_thin_target_even_when_both_samples_miss() -> TestResult {
    let (mut aot, live) = motion_drill()?;
    aot.invoke_start();
    live.invoke("start", &[])?;
    strike_tick(&mut aot, &live, 1.0)?;
    assert!(!aot.get_running());
    assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (1, 1));
    assert!(!aot.get_flat_overlap() && !aot.get_depth_overlap());
    assert_eq!(aot.get_flat_sample().x.0, 300.0);
    assert_eq!(aot.get_depth_sample().x, 0.5);

    aot.invoke_start();
    live.invoke("start", &[])?;
    strike_tick(&mut aot, &live, 0.25)?;
    assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (0, 0));
    assert_eq!(aot.get_flat_sample().x.0, 62.0);
    assert_eq!(aot.get_depth_sample().x, -0.5);
    strike_tick(&mut aot, &live, 0.25)?;
    assert!(aot.get_flat_overlap() && aot.get_depth_overlap());
    assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (1, 1));
    strike_tick(&mut aot, &live, 0.5)?;
    assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (1, 1));
    assert!(!aot.get_running());
    Ok(())
}

#[test]
fn cover_blocks_the_same_animation_in_one_step_and_across_many_samples() -> TestResult {
    let (mut aot, live) = motion_drill()?;
    aot.set_cover(true);
    live.set("cover", true.into())?;
    for (delta, count) in [(1.0, 1), (0.125, 8)] {
        aot.invoke_start();
        live.invoke("start", &[])?;
        for _ in 0..count {
            strike_tick(&mut aot, &live, delta)?;
        }
        assert!(!aot.get_running());
        assert!(aot.get_flat_blocked() && aot.get_depth_blocked());
        assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (0, 0));
    }
    aot.set_cover(false);
    live.set("cover", false.into())?;
    aot.invoke_start();
    live.invoke("start", &[])?;
    strike_tick(&mut aot, &live, 1.0)?;
    assert!(!aot.get_flat_blocked() && !aot.get_depth_blocked());
    assert_eq!((aot.get_flat_hits(), aot.get_depth_hits()), (1, 1));
    Ok(())
}
