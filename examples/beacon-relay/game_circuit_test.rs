use circuit_probe_ui::CircuitProbe;
use relay_locks_ui::RelayLocks;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(source, file, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

struct Both {
    native: UiDriver<RelayLocks>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let live = interpret(
            include_str!("relay-locks.xr"),
            "examples/beacon-relay/relay-locks.xr",
            "RelayLocks",
        )?;
        live.set("automatic", false.into())?;
        let mut native = RelayLocks::new();
        native.set_automatic(false);
        let size = Size::new(812.0, 457.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("configured", native.get_configured().into()),
            ("open", native.get_open().into()),
            ("verified", native.get_verified().into()),
            ("both-pressed", native.get_both_pressed().into()),
            ("left-pressed", native.get_left_pressed().into()),
            ("right-pressed", native.get_right_pressed().into()),
            ("left-load", native.get_left_load().into()),
            ("right-load", native.get_right_load().into()),
            ("left-count", native.get_left_count().into()),
            ("gate-height", native.get_gate_height().into()),
            ("passage-blocked", native.get_passage_blocked().into()),
            ("tick", native.get_tick().into()),
            ("opened", native.get_opened().into()),
            ("edges", native.get_edges().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn click(&mut self, id: &str) -> TestResult {
        self.native.try_click(id)?;
        self.live.try_click(id)?;
        self.check()
    }

    fn steps(&mut self, count: usize) -> TestResult {
        self.native.update(|ui| {
            for _ in 0..count {
                ui.invoke_step(false);
            }
        });
        let mut result = Ok(());
        self.live.update(|ui| {
            result = (0..count).try_for_each(|_| ui.invoke("step", &[false.into()]).map(|_| ()));
        });
        result?;
        self.check()
    }
}

#[test]
fn plate_load_deduplicates_occupants_and_uses_release_hysteresis() -> TestResult {
    let mut both = Both::open()?;
    both.click("setup-button")?;
    assert!(both.native.component().get_passage_blocked());
    both.click("amber-button")?;
    assert_eq!(both.native.component().get_left_count(), 1);
    assert!((both.native.component().get_left_load() - 0.8).abs() < 1e-6);
    assert!(!both.native.component().get_left_pressed());
    both.click("ballast-button")?;
    assert_eq!(both.native.component().get_left_count(), 2);
    assert!((both.native.component().get_left_load() - 1.5).abs() < 1e-6);
    assert!(both.native.component().get_left_pressed());
    both.click("ballast-button")?;
    assert_eq!(both.native.component().get_left_count(), 1);
    assert!(both.native.component().get_left_pressed());
    both.click("amber-button")?;
    assert_eq!(both.native.component().get_left_count(), 0);
    assert!(!both.native.component().get_left_pressed());
    Ok(())
}

#[test]
fn both_plates_must_hold_before_the_real_gate_unblocks_and_latches() -> TestResult {
    let mut both = Both::open()?;
    both.click("setup-button")?;
    both.click("amber-button")?;
    both.click("ballast-button")?;
    both.click("crate-button")?;
    assert!(both.native.component().get_both_pressed());
    both.steps(10)?;
    assert!(!both.native.component().get_open());
    both.click("crate-button")?;
    assert!(!both.native.component().get_both_pressed());
    both.click("crate-button")?;
    both.steps(10)?;
    assert!(both.native.component().get_passage_blocked());
    both.steps(1)?;
    assert!(both.native.component().get_verified());
    assert!(both.native.component().get_open());
    assert_eq!(both.native.component().get_edges(), "verified+ gate+ ");
    both.steps(1)?;
    assert!(!both.native.component().get_passage_blocked());
    assert!((both.native.component().get_gate_height() - 2.4).abs() < 1e-6);
    both.click("crate-button")?;
    assert!(!both.native.component().get_verified());
    assert!(both.native.component().get_open());
    assert_eq!(both.native.component().get_opened(), 1);
    both.click("reset-button")?;
    assert!(!both.native.component().get_open());
    both.steps(1)?;
    assert!(both.native.component().get_passage_blocked());
    Ok(())
}

fn graph_check(native: &CircuitProbe, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("tick", native.get_tick().into()),
        ("latch", native.get_latch().into()),
        ("delayed", native.get_delayed().into()),
        ("ready", native.get_ready().into()),
        ("idle", native.get_idle().into()),
        ("edges", native.get_edges().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn graphs_sort_dependencies_and_preserve_running_state_on_invalid_edits() -> TestResult {
    let live = interpret(
        include_str!("circuit-probe.xr"),
        "examples/beacon-relay/circuit-probe.xr",
        "CircuitProbe",
    )?;
    let mut native = CircuitProbe::new();
    assert_eq!(native.invoke_configure(0), "Applied");
    assert_eq!(
        live.invoke("configure", &[0_i64.into()])?,
        Some(Value::String("Applied".into()))
    );
    let model = native.model_outputs();
    let row = model.row_key(0).ok_or("missing output row")?;
    let Value::RecordList(live_model) = live.get("outputs")? else {
        return Err("missing interpreted outputs".into());
    };
    let live_row = live_model
        .model()
        .row_key(0)
        .ok_or("missing interpreted output row")?;

    live.invoke("clear-inputs", &[])?;
    native.invoke_clear_inputs();
    graph_check(&native, &live)?;
    assert!(native.get_idle());

    for count in 1..=4 {
        assert!(native.invoke_step(true, true, false, false));
        assert_eq!(
            live.invoke(
                "step",
                &[true.into(), true.into(), false.into(), false.into()]
            )?,
            Some(true.into())
        );
        graph_check(&native, &live)?;
        assert_eq!(native.get_latch(), count == 4);
        assert_eq!(native.get_delayed(), count == 4);
        assert!(native.get_ready());
        assert!(!native.get_idle());
        if count == 1 {
            assert_eq!(native.get_edges(), "a+ b+ quorum+ any+ idle- ");
        }
    }
    assert_eq!(native.get_edges(), "stage-2+ latch+ ");
    let tick = native.get_tick();
    for (mode, expected) in [
        (1, "Cycle"),
        (2, "InvalidLink"),
        (3, "DuplicateId"),
        (4, "InvalidRule"),
        (5, "InvalidLink"),
    ] {
        assert_eq!(native.invoke_configure(mode), expected);
        assert_eq!(
            live.invoke("configure", &[mode.into()])?,
            Some(Value::String(expected.into()))
        );
        graph_check(&native, &live)?;
        assert!(native.get_latch());
        assert_eq!(native.get_tick(), tick);
    }
    for kind in 0_i64..3 {
        assert!(!native.invoke_bad_input(kind));
        assert_eq!(
            live.invoke("bad-input", &[kind.into()])?,
            Some(false.into())
        );
        graph_check(&native, &live)?;
        assert!(native.get_latch());
        assert_eq!(native.get_tick(), tick);
    }
    assert_eq!(native.model_outputs().row_key(0), Some(row));
    let Value::RecordList(output) = live.get("outputs")? else {
        return Err("missing updated output model".into());
    };
    assert_eq!(output.model().row_key(0), Some(live_row));
    assert!(native.invoke_step(true, true, false, true));
    live.invoke(
        "step",
        &[true.into(), true.into(), false.into(), true.into()],
    )?;
    graph_check(&native, &live)?;
    assert!(!native.get_latch(), "reset wins while set remains high");
    Ok(())
}
