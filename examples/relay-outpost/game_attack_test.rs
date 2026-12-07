use attack_probe_ui::AttackProbe;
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
