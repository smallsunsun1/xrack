use rewind_relay_ui::{GameHistoryProbe, RewindRelay};
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("rewind-relay.xr"),
        "examples/beacon-relay/rewind-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

struct Relay {
    native: RewindRelay,
    live: Instance,
}

impl Relay {
    fn new() -> TestResult<Self> {
        Ok(Self {
            native: RewindRelay::new(),
            live: interpret("RewindRelay")?,
        })
    }

    fn check(
        &self,
        name: &str,
        arguments: &[HostValue],
        native: bool,
        expected: bool,
    ) -> TestResult {
        assert_eq!(native, expected, "{name}");
        assert_eq!(self.live.invoke(name, arguments)?, Some(expected.into()));
        for (name, value) in [
            ("pilot", self.native.get_pilot()),
            ("crate-a", self.native.get_crate_a()),
            ("crate-b", self.native.get_crate_b()),
            ("steps", self.native.get_steps()),
            ("history-index", self.native.get_history_index()),
            ("history-count", self.native.get_history_count()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.get("secured")?, self.native.get_secured().into());
        assert_eq!(
            self.live.get("can-undo")?,
            self.native.get_can_undo().into()
        );
        assert_eq!(
            self.live.get("can-redo")?,
            self.native.get_can_redo().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn move_pilot(&mut self, dx: i64, dy: i64, accepted: bool) -> TestResult {
        let moved = self.native.invoke_move(dx, dy);
        self.check("move", &[dx.into(), dy.into()], moved, accepted)
    }

    fn undo(&mut self) -> TestResult {
        let applied = self.native.invoke_undo();
        self.check("undo", &[], applied, true)
    }

    fn redo(&mut self, accepted: bool) -> TestResult {
        let applied = self.native.invoke_redo();
        self.check("redo", &[], applied, accepted)
    }
}

#[test]
fn compound_pushes_and_the_winning_board_rewind_together() -> TestResult {
    let mut relay = Relay::new()?;
    relay.move_pilot(1, 1, false)?;
    assert_eq!(relay.native.get_history_count(), 0);
    relay.move_pilot(1, 0, true)?;
    assert_eq!(relay.native.get_pilot(), 19);
    assert_eq!(relay.native.get_crate_a(), 20);
    relay.move_pilot(1, 0, true)?;
    assert_eq!(relay.native.get_pilot(), 20);
    assert_eq!(relay.native.get_crate_a(), 21);
    relay.move_pilot(0, -1, false)?;
    assert_eq!(relay.native.get_history_count(), 3);

    relay.undo()?;
    assert_eq!(relay.native.get_pilot(), 19);
    assert_eq!(relay.native.get_crate_a(), 20);
    relay.redo(true)?;
    for (dx, dy) in [(-1, 0), (0, 1), (1, 0)] {
        relay.move_pilot(dx, dy, true)?;
    }
    assert!(relay.native.get_secured());
    assert_eq!(relay.native.get_steps(), 5);
    assert_eq!(relay.native.get_history_index(), 5);
    relay.undo()?;
    assert!(!relay.native.get_secured());
    assert_eq!(relay.native.get_pilot(), 27);
    assert_eq!(relay.native.get_crate_b(), 28);
    relay.redo(true)?;
    assert!(relay.native.get_secured());

    relay.undo()?;
    relay.move_pilot(-1, 0, true)?;
    assert_eq!(relay.native.get_pilot(), 26);
    assert_eq!(relay.native.get_crate_b(), 28);
    assert_eq!(relay.native.get_history_count(), 6);
    relay.redo(false)?;
    Ok(())
}

struct Probe {
    native: GameHistoryProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        let mut probe = Self {
            native: GameHistoryProbe::new(),
            live: interpret("GameHistoryProbe")?,
        };
        let begun = probe.native.invoke_begin();
        probe.check("begin", &[], begun, true)?;
        Ok(probe)
    }

    fn check(&self, name: &str, args: &[HostValue], native: bool, expected: bool) -> TestResult {
        assert_eq!(native, expected, "{name}");
        assert_eq!(
            self.live.invoke(name, args)?,
            Some(expected.into()),
            "{name}"
        );
        assert_eq!(self.live.get("count")?, self.native.get_count().into());
        assert_eq!(self.live.get("index")?, self.native.get_index().into());
        assert_eq!(self.live.get("label")?, self.native.get_label().into());
        assert_eq!(
            self.live.get("restored")?,
            self.native.get_restored().into()
        );
        assert_eq!(
            self.live.get("can-redo")?,
            self.native.get_can_redo().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn record(&mut self, value: i64) -> TestResult {
        let result = self.native.invoke_record(value);
        self.check("record", &[value.into()], result, true)
    }

    fn seek(&mut self, index: i64, accepted: bool) -> TestResult {
        let applied = self.native.invoke_seek(index);
        self.check("seek", &[index.into()], applied, accepted)
    }
}

#[test]
fn snapshots_are_detached_and_a_rejected_restore_leaves_the_cursor_in_place() -> TestResult {
    let mut probe = Probe::new()?;
    probe.record(1)?;
    probe.native.invoke_mutate(77);
    probe.live.invoke("mutate", &[77_i64.into()])?;
    probe.native.set_accept_restore(false);
    probe.live.set("accept-restore", false.into())?;
    probe.seek(0, false)?;
    assert_eq!(probe.native.get_index(), 1);
    assert_eq!(probe.native.get_restored(), -1);
    probe.native.set_accept_restore(true);
    probe.live.set("accept-restore", true.into())?;
    probe.seek(0, true)?;
    assert_eq!(probe.native.get_restored(), 0);
    probe.native.invoke_mutate_restored_view();
    probe.live.invoke("mutate-restored-view", &[])?;
    probe.seek(1, true)?;
    assert_eq!(probe.native.get_restored(), 1);
    probe.seek(0, true)?;
    assert_eq!(probe.native.get_restored(), 0);
    Ok(())
}

#[test]
fn capacity_trims_the_oldest_states_and_invalid_records_keep_the_redo_branch() -> TestResult {
    let mut probe = Probe::new()?;
    for value in [1, 2, 3] {
        probe.record(value)?;
    }
    assert_eq!(probe.native.get_count(), 3);
    probe.seek(0, true)?;
    assert_eq!(probe.native.get_restored(), 1);
    assert!(probe.native.get_can_redo());
    let invalid = probe.native.invoke_invalid();
    probe.check("invalid", &[], invalid, false)?;
    assert!(probe.native.get_can_redo());
    assert_eq!(probe.native.get_count(), 3);
    probe.record(8)?;
    assert_eq!(probe.native.get_count(), 2);
    assert!(!probe.native.get_can_redo());
    let redo = probe.native.invoke_redo();
    probe.check("redo", &[], redo, false)?;
    let undo = probe.native.invoke_undo();
    probe.check("undo", &[], undo, true)?;
    assert_eq!(probe.native.get_restored(), 1);
    Ok(())
}
