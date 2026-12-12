use rig_hangar_ui::RigHangar;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Both {
    aot: UiDriver<RigHangar>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let preview = xrack_compiler::prepare_preview(
            include_str!("rig-hangar.xr"),
            "examples/beacon-relay/rig-hangar.xr",
            Default::default(),
        )?;
        let size = Size::new(730.0, 443.0);
        let live = Program::from_module(&preview.module)?.create("RigHangar")?;
        Ok(Self {
            aot: UiDriver::headless(RigHangar::new(), size),
            live: UiDriver::headless(live, size),
        })
    }

    fn check(&self) -> TestResult {
        let app = self.aot.component();
        let values: [(&str, Value); 9] = [
            ("planar-joint", app.get_planar_joint().into()),
            ("spatial-joint", app.get_spatial_joint().into()),
            ("planar-body", app.get_planar_body().into()),
            ("spatial-body", app.get_spatial_body().into()),
            ("planar-travel", app.get_planar_travel().into()),
            ("spatial-travel", app.get_spatial_travel().into()),
            ("reserved-body", app.get_reserved_body().into()),
            ("accepted", app.get_accepted().into()),
            ("checkpoint-ready", app.get_checkpoint_ready().into()),
        ];
        for (name, value) in values {
            assert_eq!(self.live.component().get(name)?, value, "{name}");
        }
        assert_eq!(self.live.component().take_error(), None);
        Ok(())
    }

    fn click(&mut self, control: &str) -> TestResult {
        self.aot.click(control);
        self.live.click(control);
        self.check()
    }

    fn set_invalid_link(&mut self, invalid: bool) -> TestResult {
        self.aot.update(|app| app.set_invalid_link(invalid));
        let mut result = None;
        self.live
            .update(|app| result = Some(app.set("invalid-link", invalid.into())));
        result.ok_or("interpreter did not edit the joint endpoint")??;
        self.check()
    }
}

#[test]
fn a_live_joint_survives_sync_and_failed_migration_then_unloads_with_its_bodies() -> TestResult {
    let mut both = Both::open()?;
    both.click("mount-button")?;
    both.click("sync-button")?;
    let planar = both.aot.component();
    let joint = planar.get_planar_joint();
    let gate = planar.get_planar_body();
    assert!(joint > 0 && gate > 0 && planar.get_accepted());
    both.click("open-button")?;
    both.click("step-button")?;
    let first = both.aot.component().get_planar_travel();
    assert!(first > 0.05 && first < 1.18, "first position {first}");

    both.click("sync-button")?;
    assert_eq!(both.aot.component().get_planar_joint(), joint);
    assert_eq!(both.aot.component().get_planar_body(), gate);
    assert_eq!(both.aot.component().get_planar_travel(), first);
    both.click("to-spatial")?;
    both.set_invalid_link(true)?;
    both.click("sync-button")?;
    assert!(!both.aot.component().get_accepted());
    assert_eq!(both.aot.component().get_spatial_body(), 0);
    assert_eq!(both.aot.component().get_spatial_joint(), 0);
    both.set_invalid_link(false)?;
    both.click("to-reserved")?;
    both.click("sync-button")?;
    let rejected = both.aot.component();
    let wall = rejected.get_reserved_body();
    assert!(wall > 0 && !rejected.get_accepted());
    assert_eq!(rejected.get_planar_joint(), joint);
    assert_eq!(rejected.get_planar_body(), gate);
    both.click("step-button")?;
    assert!(both.aot.component().get_planar_travel() > first + 0.025);

    both.click("to-spatial")?;
    both.click("sync-button")?;
    let spatial = both.aot.component();
    let spatial_joint = spatial.get_spatial_joint();
    assert!(spatial.get_accepted() && spatial_joint > 0 && spatial.get_spatial_body() > 0);
    assert_eq!(spatial.get_planar_joint(), 0);
    assert_eq!(spatial.get_planar_body(), 0);
    assert_eq!(spatial.get_spatial_travel(), 0.0);
    both.click("open-button")?;
    both.click("step-button")?;
    assert!(both.aot.component().get_spatial_travel() > 0.05);

    both.click("mount-button")?;
    let unloaded = both.aot.component();
    assert_eq!(unloaded.get_spatial_joint(), 0);
    assert_eq!(unloaded.get_spatial_body(), 0);
    assert_eq!(unloaded.get_reserved_body(), wall);
    both.click("mount-button")?;
    both.click("sync-button")?;
    assert!(both.aot.component().get_spatial_joint() > spatial_joint);
    Ok(())
}

#[test]
fn a_snapshot_restores_a_recreated_gate_and_continues_its_motor_in_both_worlds() -> TestResult {
    let mut both = Both::open()?;
    for control in [
        "mount-button",
        "sync-button",
        "open-button",
        "step-button",
        "save-button",
    ] {
        both.click(control)?;
    }
    let app = both.aot.component();
    let joint = app.get_planar_joint();
    let saved_travel = app.get_planar_travel();
    assert!(app.get_checkpoint_ready() && saved_travel > 0.05);
    let mut tokens = Vec::new();
    both.aot.update(|app| tokens = app.invoke_capture_motion());
    assert_eq!(
        both.live.component().invoke("capture-motion", &[])?,
        Some(Value::StringList(tokens.clone()))
    );

    for control in ["mount-button", "mount-button", "sync-button"] {
        both.click(control)?;
    }
    assert_ne!(both.aot.component().get_planar_joint(), joint);
    assert_eq!(both.aot.component().get_planar_travel(), 0.0);
    both.click("restore-button")?;
    assert!((both.aot.component().get_planar_travel() - saved_travel).abs() < 1e-5);
    both.click("step-button")?;
    assert!(both.aot.component().get_planar_travel() > saved_travel + 0.025);

    both.click("to-spatial")?;
    both.click("sync-button")?;
    assert_eq!(both.aot.component().get_spatial_travel(), 0.0);
    let mut corrupt = tokens;
    let index = corrupt
        .iter()
        .position(|token| token == "carriage")
        .ok_or("missing joint row")?;
    corrupt[index + 3] = "wrong-gate".into();
    both.aot
        .update(|app| assert!(!app.invoke_apply_motion(corrupt.clone())));
    assert_eq!(
        both.live
            .component()
            .invoke("apply-motion", &[Value::StringList(corrupt)])?,
        Some(false.into())
    );
    both.check()?;
    assert_eq!(both.aot.component().get_spatial_travel(), 0.0);
    both.click("restore-button")?;
    assert!((both.aot.component().get_spatial_travel() - saved_travel).abs() < 1e-5);
    both.click("step-button")?;
    assert!(both.aot.component().get_spatial_travel() > saved_travel + 0.025);
    Ok(())
}
