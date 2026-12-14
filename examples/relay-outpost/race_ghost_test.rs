use race_ghost_probe_ui::RaceGhostProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Ghost {
    aot: RaceGhostProbe,
    live: Instance,
}

impl Ghost {
    fn new() -> TestResult<Self> {
        let path = "examples/relay-outpost/race-ghost-probe.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("race-ghost-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
        Ok(Self {
            aot: RaceGhostProbe::new(),
            live: program.create("RaceGhostProbe")?,
        })
    }

    fn observe(&self) -> TestResult {
        for (prop, value) in [
            ("recording", self.aot.get_recording().into()),
            ("has-best", self.aot.get_has_best().into()),
            ("has-pose", self.aot.get_has_pose().into()),
            ("best-time", self.aot.get_best_time().into()),
            ("comparable", self.aot.get_comparable().into()),
            ("gap", self.aot.get_gap().into()),
            ("spatial-x", self.aot.get_spatial_x().into()),
            ("flat-x", self.aot.get_flat_x().into()),
            ("angle", self.aot.get_angle().into()),
            ("facing", self.aot.get_facing().into()),
        ] {
            assert_eq!(self.live.get(prop)?, value, "{prop}");
        }
        assert_eq!(self.aot.get_spatial_x(), self.aot.get_flat_x());
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn check(&self, action: &str, args: &[HostValue], accepted: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(action, args)?,
            Some(accepted.into()),
            "{action}"
        );
        self.observe()
    }

    fn begin(&mut self, x: f64, angle: f64) -> TestResult {
        assert!(self.aot.invoke_begin(x, angle));
        self.check("begin", &[x.into(), angle.into()], true)
    }

    fn capture(&mut self, time: f64, x: f64, angle: f64, cut: bool, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_capture(time, x, angle, cut), accepted);
        self.check(
            "capture",
            &[time.into(), x.into(), angle.into(), cut.into()],
            accepted,
        )
    }

    fn split(&mut self, gate: &str, elapsed: f64, finish: bool, accepted: bool) -> TestResult {
        assert_eq!(
            self.aot.invoke_split(gate.into(), elapsed, finish),
            accepted
        );
        self.check(
            "split",
            &[gate.to_owned().into(), elapsed.into(), finish.into()],
            accepted,
        )
    }

    fn seek(&mut self, time: f64, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_seek(time), accepted);
        self.check("seek", &[time.into()], accepted)
    }
}

#[test]
fn seeks_poses_and_preserves_teleports_and_the_exact_finish() -> TestResult {
    let mut ghost = Ghost::new()?;
    ghost.seek(0.0, false)?;
    ghost.begin(0.0, 170.0)?;
    ghost.capture(1.0, 10.0, -170.0, false, true)?;
    ghost.split("Ridge", 0.6, false, true)?;
    ghost.capture(2.0, 120.0, 90.0, true, true)?;
    ghost.capture(4.0, 160.0, 90.0, false, true)?;
    ghost.split("Finish", 3.5, true, true)?;
    assert_eq!(ghost.aot.get_best_time(), 3.5);
    assert!(!ghost.aot.get_recording());

    ghost.seek(0.5, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 5.0);
    assert!((ghost.aot.get_angle().abs() - 180.0).abs() < 1e-8);
    assert!((ghost.aot.get_facing().x + 1.0).abs() < 1e-8);
    ghost.seek(1.5, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 10.0);
    ghost.seek(2.0, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 120.0);
    ghost.seek(30.0, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 150.0);
    ghost.seek(0.25, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 2.5);
    ghost.seek(-1.0, false)?;
    Ok(())
}

#[test]
fn compares_gate_splits_and_replaces_only_a_faster_completed_record() -> TestResult {
    let mut ghost = Ghost::new()?;
    ghost.begin(0.0, 0.0)?;
    ghost.capture(3.0, 30.0, 0.0, false, true)?;
    ghost.split("Ridge", 1.0, false, true)?;
    ghost.split("Finish", 3.1, true, false)?;
    ghost.split("Finish", 2.5, true, true)?;

    ghost.begin(100.0, 0.0)?;
    ghost.capture(4.0, 140.0, 0.0, false, true)?;
    ghost.split("Ridge", 1.5, false, true)?;
    assert!(ghost.aot.get_comparable());
    assert_eq!(ghost.aot.get_gap(), 0.5);
    ghost.split("Finish", 3.5, true, true)?;
    assert_eq!(ghost.aot.get_best_time(), 2.5);
    assert_eq!(ghost.aot.get_gap(), 1.0);
    ghost.seek(0.5, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 5.0);

    ghost.begin(100.0, 0.0)?;
    ghost.capture(2.0, 120.0, 0.0, false, true)?;
    ghost.split("Other gate", 0.25, false, true)?;
    assert!(!ghost.aot.get_comparable());
    ghost.split("Finish", 1.5, true, true)?;
    assert!(!ghost.aot.get_comparable());
    assert_eq!(ghost.aot.get_best_time(), 2.5);

    ghost.begin(100.0, 0.0)?;
    ghost.capture(2.0, 120.0, 0.0, false, true)?;
    ghost.split("Ridge", 0.25, false, true)?;
    ghost.split("Finish", 1.5, true, true)?;
    assert_eq!(ghost.aot.get_gap(), -1.0);
    assert_eq!(ghost.aot.get_best_time(), 1.5);
    ghost.seek(0.5, true)?;
    assert_eq!(ghost.aot.get_flat_x(), 105.0);

    ghost.aot.set_capacity(2);
    ghost.live.set("capacity", 2_i64.into())?;
    ghost.begin(0.0, 0.0)?;
    ghost.capture(0.5, 5.0, 0.0, false, true)?;
    ghost.capture(0.5, 5.0, 0.0, false, false)?;
    assert!(ghost.aot.get_recording());
    ghost.capture(0.6, 6.0, 0.0, false, false)?;
    assert!(!ghost.aot.get_recording());
    assert_eq!(ghost.aot.get_best_time(), 1.5);
    ghost.aot.invoke_clear();
    ghost.live.invoke("clear", &[])?;
    assert!(!ghost.aot.get_has_best());
    ghost.observe()
}

#[test]
fn binary_search_handles_nonuniform_timestamps() -> TestResult {
    let mut ghost = Ghost::new()?;
    ghost.begin(0.0, 0.0)?;
    for frame in 1..=33 {
        let sample = f64::from(frame);
        ghost.capture(sample * sample, sample, 0.0, false, true)?;
    }
    ghost.split("Finish", 1089.0, true, true)?;
    for (time, x) in [(842.0, 29.0 + 1.0 / 59.0), (4.0, 2.0), (702.5, 26.5)] {
        ghost.seek(time, true)?;
        assert!((ghost.aot.get_flat_x() - x).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn archive_roundtrip_preserves_the_exact_finish_and_rejects_damage_before_replacement() -> TestResult
{
    let mut source = Ghost::new()?;
    source.begin(3.0, 170.0)?;
    source.capture(1.0, 45.0, -170.0, false, true)?;
    source.split("Ridge · 山脊", 0.123_456_789_123_456_78, false, true)?;
    source.capture(2.0, 96.0, 25.0, true, true)?;
    source.capture(5.0, 160.0, 45.0, false, true)?;
    let finish = 4.012_345_678_901_234;
    source.split("Finish", finish, true, true)?;
    let tokens = source
        .aot
        .invoke_export_save()
        .into_iter()
        .collect::<Vec<_>>();
    assert!(!tokens.is_empty());
    assert_eq!(
        source.live.invoke("export-save", &[])?,
        Some(HostValue::StringList(tokens.clone()))
    );

    let mut restored = Ghost::new()?;
    let expect = |ghost: &mut Ghost, tokens: &[String], accepted: bool| -> TestResult {
        assert_eq!(ghost.aot.invoke_import_save(tokens.to_vec()), accepted);
        ghost.check(
            "import-save",
            &[HostValue::StringList(tokens.to_vec())],
            accepted,
        )
    };
    let record = xrack_runtime::world::RaceGhostRecording::decode("test-course/1", &tokens)
        .ok_or("the native ghost decoder rejected the recording")?;
    let repacked = record.encode("test-course/1");
    assert_eq!(repacked, tokens);
    let mut direct = xrack_runtime::native::racing::RaceGhost::default();
    assert!(direct.restore(record, 65536, true));
    expect(&mut restored, &repacked, true)?;
    assert_eq!(restored.aot.get_best_time(), finish);
    for time in [0.123_456_789_123_456_78, 1.5, 2.0, finish, 12.0] {
        source.seek(time, true)?;
        restored.seek(time, true)?;
        assert!(direct.seek(time));
        assert_eq!(direct.status().pose.position.x, source.aot.get_flat_x());
        assert_eq!(restored.aot.get_flat_x(), source.aot.get_flat_x());
        assert!((restored.aot.get_angle() - source.aot.get_angle()).abs() < 1e-10);
    }

    restored.begin(14.0, 0.0)?;
    for patch in [
        (0, "xrack-race-ghost-99"),
        (1, "other-course/1"),
        (2, "9223372036854775807"),
        (4, "0 nan 0 0 0 0 0 1 0"),
        (4, "0 0 0 0 0 0 0 0 0"),
        (5, "0 0 0 0 0 0 0 1 0"),
        (tokens.len() - 1, "1 4 4 1 1"),
        (tokens.len() - 1, "1 4 4 1 0"),
    ] {
        let mut damaged = tokens.clone();
        damaged[patch.0] = patch.1.to_string();
        expect(&mut restored, &damaged, false)?;
        assert_eq!(restored.aot.get_best_time(), finish);
        assert!(restored.aot.get_recording());
    }
    restored.capture(1.0, 15.0, 0.0, false, true)?;
    restored.split("Ridge · 山脊", 0.25, false, true)?;
    assert!(restored.aot.get_comparable());
    assert!((restored.aot.get_gap() - (0.25 - 0.123_456_789_123_456_78)).abs() < 1e-14);
    Ok(())
}
