use state_machine_probe_ui::StateMachineProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Pair {
    aot: StateMachineProbe,
    live: Instance,
}

impl Pair {
    fn new() -> TestResult<Self> {
        let path = "examples/relay-outpost/state-machine-probe.xr";
        let module = xrack_compiler::prepare_preview(
            include_str!("state-machine-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&module.module, path, None)?;
        let mut pair = Self {
            aot: StateMachineProbe::new(),
            live: program.create("StateMachineProbe")?,
        };
        pair.begin("")?;
        assert_eq!(
            pair.aot.get_trace(),
            "+cycle:warm+motor:warm+warm:warm=warm"
        );
        assert_eq!(pair.aot.get_ticket(), 1);
        Ok(pair)
    }

    fn check(&self, method: &str, args: &[HostValue], expected: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(method, args)?,
            Some(expected.into()),
            "{method}"
        );
        for (name, value) in [
            ("current", self.aot.get_current().into()),
            ("ticket", self.aot.get_ticket().into()),
            ("age", self.aot.get_age().into()),
            ("elapsed", self.aot.get_elapsed().into()),
            ("tick", self.aot.get_tick().into()),
            ("cycling", self.aot.get_cycling().into()),
            ("running", self.aot.get_running().into()),
            ("trace", self.aot.get_trace().into()),
            ("issue", self.aot.get_issue().into()),
            ("restores", self.aot.get_restores().into()),
        ] {
            assert_eq!(self.live.get(name)?, value, "after {method}, {name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn begin(&mut self, invalid: &str) -> TestResult {
        assert_eq!(self.aot.invoke_begin(invalid.into()), invalid.is_empty());
        self.check("begin", &[invalid.to_owned().into()], invalid.is_empty())?;
        assert_eq!(self.aot.get_issue(), invalid);
        Ok(())
    }

    fn step(&mut self) -> TestResult {
        assert!(self.aot.invoke_step());
        self.check("step", &[], true)
    }

    fn send(&mut self, name: &str, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_send(name.into()), accepted);
        self.check("send", &[name.to_owned().into()], accepted)
    }
}

#[test]
fn sibling_change_keeps_parent_deadline_and_highest_priority_wins() -> TestResult {
    let mut pair = Pair::new()?;
    pair.step()?;
    assert_eq!(pair.aot.get_age(), 1);
    pair.step()?;
    assert_eq!(pair.aot.get_trace(), "-warm:warm+ready:ready=ready");
    assert_eq!((pair.aot.get_elapsed(), pair.aot.get_age()), (2, 0));
    pair.step()?;
    pair.step()?;
    assert_eq!((pair.aot.get_elapsed(), pair.aot.get_age()), (4, 2));
    pair.step()?;
    assert_eq!(
        pair.aot.get_trace(),
        "-ready:ready-motor:ready-cycle:ready+idle:idle=idle"
    );
    assert!(!pair.aot.get_cycling());
    assert_eq!(pair.aot.get_elapsed(), -1);
    pair.send("again", true)?;
    assert_eq!(pair.aot.get_current(), "warm");
    assert_eq!(pair.aot.get_elapsed(), 0);
    Ok(())
}

#[test]
fn guards_depth_and_order_break_ties_and_stale_completions_are_rejected() -> TestResult {
    let mut pair = Pair::new()?;
    pair.send("", false)?;
    pair.send("unknown", false)?;
    pair.send("go", true)?;
    assert_eq!(pair.aot.get_current(), "done");
    pair.send("abort", true)?;
    pair.send("again", true)?;
    pair.aot.set_powered(true);
    pair.live.set("powered", true.into())?;
    pair.send("go", true)?;
    assert_eq!(pair.aot.get_current(), "ready");
    let ticket = pair.aot.get_ticket();
    pair.send("reset", true)?;
    assert_eq!(
        pair.aot.get_trace(),
        "-ready:ready-motor:ready-cycle:ready+cycle:warm+motor:warm+warm:warm=warm"
    );
    pair.send("go", true)?;
    for (token, accepted) in [(ticket, false), (pair.aot.get_ticket(), true)] {
        assert_eq!(pair.aot.invoke_deliver(token, "finish".into()), accepted);
        pair.check(
            "deliver",
            &[token.into(), "finish".to_owned().into()],
            accepted,
        )?;
    }
    assert_eq!(pair.aot.get_current(), "done");
    Ok(())
}

#[test]
fn failed_replacements_and_external_model_edits_leave_the_live_graph_intact() -> TestResult {
    let mut pair = Pair::new()?;
    pair.step()?;
    for bad in ["start", "id", "parent", "initial", "transition", "trigger"] {
        pair.begin(bad)?;
        assert_eq!(pair.aot.get_current(), "warm");
        assert_eq!((pair.aot.get_age(), pair.aot.get_ticket()), (1, 1));
        assert_eq!(pair.aot.get_trace(), "");
    }
    pair.step()?;
    assert_eq!(pair.aot.get_current(), "ready");
    pair.begin("")?;
    pair.aot.invoke_discard_inputs();
    pair.live.invoke("discard-inputs", &[])?;
    pair.step()?;
    pair.send("repeat", true)?;
    assert_eq!(pair.aot.get_trace(), "-warm:warm+warm:warm=warm");
    assert_eq!((pair.aot.get_age(), pair.aot.get_elapsed()), (0, 1));
    pair.step()?;
    pair.step()?;
    assert_eq!(pair.aot.get_current(), "ready");
    let last = pair.aot.get_ticket();
    assert!(pair.aot.invoke_stop());
    pair.check("stop", &[], true)?;
    assert_eq!(
        pair.aot.get_trace(),
        "-ready:ready-motor:ready-cycle:ready="
    );
    assert_eq!((pair.aot.get_age(), pair.aot.get_ticket()), (-1, 0));
    assert!(!pair.aot.invoke_step());
    pair.check("step", &[], false)?;
    pair.send("abort", false)?;
    pair.begin("")?;
    assert!(pair.aot.get_ticket() > last);
    Ok(())
}

impl Pair {
    fn save(&mut self) -> TestResult<Vec<String>> {
        let tokens = self.aot.invoke_export_save();
        assert_eq!(
            self.live.invoke("export-save", &[])?,
            Some(HostValue::StringList(tokens.clone()))
        );
        Ok(tokens)
    }

    fn restore(&mut self, tokens: Vec<String>, expected: bool) -> TestResult {
        assert_eq!(self.aot.invoke_import_save(tokens.clone()), expected);
        self.check("import-save", &[HostValue::StringList(tokens)], expected)
    }
}

#[test]
fn restoring_renews_the_ticket_without_replaying_entry_actions_or_restarting_deadlines()
-> TestResult {
    let mut pair = Pair::new()?;
    for _ in 0..3 {
        pair.step()?;
    }
    let old_ticket = pair.aot.get_ticket();
    assert!(pair.aot.invoke_capture());
    pair.check("capture", &[], true)?;
    pair.step()?;
    pair.step()?;
    let old_sequence = pair.aot.get_ticket();
    assert_eq!(pair.aot.get_current(), "idle");
    pair.aot.invoke_discard_inputs();
    pair.live.invoke("discard-inputs", &[])?;
    for iteration in 1..=2 {
        assert!(pair.aot.invoke_rewind());
        pair.check("rewind", &[], true)?;
        assert_eq!(pair.aot.get_restores(), iteration);
        assert!(pair.aot.get_ticket() > old_sequence);
        assert_eq!(
            pair.aot.get_trace(),
            format!("~ready:ready:{}", pair.aot.get_ticket())
        );
        assert_eq!((pair.aot.get_age(), pair.aot.get_elapsed()), (1, 3));
        assert!(!pair.aot.invoke_deliver(old_ticket, "finish".into()));
        pair.check(
            "deliver",
            &[old_ticket.into(), "finish".to_owned().into()],
            false,
        )?;
        pair.step()?;
    }
    pair.aot.invoke_erase_copy();
    pair.live.invoke("erase-copy", &[])?;
    assert!(!pair.aot.invoke_rewind());
    pair.check("rewind", &[], false)?;
    assert_eq!((pair.aot.get_age(), pair.aot.get_elapsed()), (2, 4));
    pair.step()?;
    assert_eq!(pair.aot.get_current(), "idle");
    Ok(())
}

#[test]
fn files_restore_into_a_stopped_machine_and_invalid_paths_are_atomic() -> TestResult {
    let mut pair = Pair::new()?;
    for _ in 0..3 {
        pair.step()?;
    }
    let saved = pair.save()?;
    assert_eq!(
        saved,
        [
            "xrack-state-machine-1",
            "probe/1",
            "3",
            "2",
            "cycle",
            "0",
            "motor",
            "0",
            "ready",
            "2"
        ]
    );
    assert!(pair.aot.invoke_stop());
    pair.check("stop", &[], true)?;
    assert!(pair.save()?.is_empty());
    pair.restore(saved.clone(), true)?;
    assert_eq!((pair.aot.get_age(), pair.aot.get_elapsed()), (1, 3));
    assert_eq!(pair.aot.get_restores(), 1);
    let checkpoint = pair.save()?;
    for (index, invalid) in [
        (0, "old"),
        (1, "other"),
        (2, "-1"),
        (2, "9223372036854775807"),
        (3, "0"),
        (3, "9223372036854775807"),
        (4, "motor"),
        (5, "-1"),
        (6, "idle"),
        (6, "cycle"),
        (7, "3"),
        (8, "missing"),
        (9, "4"),
        (9, "oops"),
    ] {
        let mut bad = saved.clone();
        bad[index] = invalid.into();
        pair.restore(bad, false)?;
        assert_eq!(pair.save()?, checkpoint);
    }
    for end in 0..saved.len() {
        pair.restore(saved[..end].to_vec(), false)?;
        assert_eq!(pair.save()?, checkpoint);
    }
    assert_eq!(pair.aot.get_restores(), 1);
    pair.step()?;
    pair.step()?;
    assert_eq!(pair.aot.get_current(), "idle");
    Ok(())
}
