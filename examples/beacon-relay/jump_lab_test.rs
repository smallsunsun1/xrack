use jump_lab_ui::{AuthoredAirJumpProbe, JumpLab};
use xrack_interpreter::{Instance, Program};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn live_component(name: &str) -> TestResult<Instance> {
    let prepared = xrack_compiler::prepare_preview(
        include_str!("jump-lab.xr"),
        "examples/beacon-relay/jump-lab.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&prepared.module)?.create(name)?)
}

fn lab() -> TestResult<(JumpLab, Instance)> {
    let live = live_component("JumpLab")?;
    let mut native = JumpLab::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    Ok((native, live))
}

fn advance(native: &mut JumpLab, live: &Instance, press: bool, release: bool) -> TestResult {
    native.invoke_advance(press, release);
    live.invoke("advance", &[press.into(), release.into()])?;
    for (name, value) in [
        ("planar-peak", native.get_planar_peak().into()),
        ("spatial-peak", native.get_spatial_peak().into()),
        ("planar-pending", native.get_planar_pending().into()),
        ("planar-position", native.get_planar_position().into()),
        ("spatial-position", native.get_spatial_position().into()),
        ("planar-jumps", native.get_planar_jumps().into()),
        ("spatial-jumps", native.get_spatial_jumps().into()),
        ("planar-air-jumps", native.get_planar_air_jumps().into()),
        ("spatial-air-jumps", native.get_spatial_air_jumps().into()),
        ("planar-left", native.get_planar_left().into()),
        ("spatial-left", native.get_spatial_left().into()),
        ("air-events", native.get_air_events().into()),
        ("settled", native.get_settled().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn run(
    native: &mut JumpLab,
    live: &Instance,
    drop: bool,
    release_at: Option<usize>,
) -> TestResult<(f64, f64)> {
    native.invoke_reset(drop);
    live.invoke("reset", &[drop.into()])?;
    for frame in 0..120 {
        let release = release_at == Some(frame);
        let press = frame == 0;
        advance(native, live, press, release)?;
        if drop && frame == 0 {
            assert!(native.get_planar_pending());
            assert_eq!(
                (native.get_planar_jumps(), native.get_spatial_jumps()),
                (0, 0)
            );
        }
        if native.get_settled() {
            assert_eq!(
                (native.get_planar_jumps(), native.get_spatial_jumps()),
                (1, 1)
            );
            return Ok((native.get_planar_peak(), native.get_spatial_peak()));
        }
    }
    panic!("the jump did not launch and settle");
}

#[test]
fn extra_jumps_spend_one_charge_and_landing_refills_it() -> TestResult {
    let (mut native, live) = lab()?;
    native.set_extra_jumps(1);
    live.set("extra-jumps", 1_i64.into())?;
    native.invoke_reset(false);
    live.invoke("reset", &[false.into()])?;
    for frame in 0..130 {
        advance(&mut native, &live, matches!(frame, 0 | 20 | 22), false)?;
        if frame == 0 {
            assert_eq!(
                (native.get_planar_left(), native.get_spatial_left()),
                (1, 1)
            );
        } else if frame == 20 {
            assert_eq!(
                (native.get_planar_left(), native.get_spatial_left()),
                (0, 0)
            );
            assert_eq!(
                (
                    native.get_planar_air_jumps(),
                    native.get_spatial_air_jumps()
                ),
                (1, 1)
            );
            assert_eq!(native.get_air_events(), 1);
        } else if frame == 22 {
            assert!(native.get_planar_pending());
            assert_eq!(
                (native.get_planar_jumps(), native.get_spatial_jumps()),
                (2, 2)
            );
        }
        if native.get_settled() {
            assert_eq!(
                (native.get_planar_left(), native.get_spatial_left()),
                (1, 1)
            );
            assert_eq!(
                (native.get_planar_jumps(), native.get_spatial_jumps()),
                (2, 2)
            );
            assert!(native.get_planar_peak() > 1.6 && native.get_spatial_peak() > 1.6);
            assert_eq!(native.get_air_events(), 1);
            return Ok(());
        }
    }
    panic!("double jump did not settle");
}

#[test]
fn declarative_capsules_report_air_jumps_and_preserve_spending_when_reconfigured() -> TestResult {
    let live = live_component("AuthoredAirJumpProbe")?;
    let size = Size::new(320.0, 240.0);
    let mut native = UiDriver::headless(AuthoredAirJumpProbe::new(), size);
    let mut interpreted = UiDriver::headless(live.clone(), size);
    let step = |native: &mut UiDriver<AuthoredAirJumpProbe>,
                interpreted: &mut UiDriver<Instance>| {
        native.update(|component| component.invoke_advance());
        interpreted.update(|component| {
            component.invoke("advance", &[]).unwrap();
        });
    };
    let check = |native: &UiDriver<AuthoredAirJumpProbe>, left: i64, launches: i64| -> TestResult {
        assert_eq!(native.component().get_remaining(), left);
        assert_eq!(native.component().get_launches(), launches);
        assert_eq!(live.get("remaining")?, left.into());
        assert_eq!(live.get("launches")?, launches.into());
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    step(&mut native, &mut interpreted);
    check(&native, 1_i64, 0_i64)?;
    for (left, launches) in [(1, 0), (0, 1)] {
        native.update(|component| assert!(component.invoke_jump()));
        interpreted.update(|component| {
            assert_eq!(component.invoke("jump", &[]).unwrap(), Some(true.into()));
        });
        check(&native, left, launches)?;
        step(&mut native, &mut interpreted);
    }
    native.update(|component| component.set_charges(2));
    interpreted.update(|component| component.set("charges", 2_i64.into()).unwrap());
    check(&native, 1, 1)?;
    native.update(|component| assert!(component.invoke_jump()));
    interpreted.update(|component| {
        assert_eq!(component.invoke("jump", &[]).unwrap(), Some(true.into()));
    });
    check(&native, 0, 2)?;
    Ok(())
}

#[test]
fn tap_late_release_and_buffered_tap_choose_the_expected_jump_height() -> TestResult {
    let (mut native, live) = lab()?;
    let full = run(&mut native, &live, false, None)?;
    let short = run(&mut native, &live, false, Some(0))?;
    let delayed = run(&mut native, &live, false, Some(8))?;
    let buffered = run(&mut native, &live, true, Some(0))?;
    for (full, short, delayed, buffered) in [
        (full.0, short.0, delayed.0, buffered.0),
        (full.1, short.1, delayed.1, buffered.1),
    ] {
        assert!((1.0..1.2).contains(&full), "{full}");
        assert!((0.15..0.27).contains(&short), "{short}");
        assert!(delayed > short + 0.3 && delayed < full - 0.15, "{delayed}");
        assert!((buffered - short).abs() < 0.06, "{buffered} vs {short}");
    }

    native.set_cut_factor(1.0);
    live.set("cut-factor", 1.0.into())?;
    assert_eq!(run(&mut native, &live, false, Some(0))?, full);
    Ok(())
}
