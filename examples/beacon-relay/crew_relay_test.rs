use crew_relay_ui::{CrewRelay, SelectionProbe};
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("crew-relay.xr"),
        "examples/beacon-relay/crew-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

struct Probe {
    native: SelectionProbe,
    live: Instance,
}

impl Probe {
    fn new() -> TestResult<Self> {
        let mut probe = Self {
            native: SelectionProbe::new(),
            live: interpret("SelectionProbe")?,
        };
        probe.sync(0, true)?;
        Ok(probe)
    }

    fn compare(&self) -> TestResult {
        assert_eq!(
            self.live.get("selected")?,
            self.native.get_selected().into()
        );
        assert_eq!(self.live.get("primary")?, self.native.get_primary().into());
        assert_eq!(self.live.get("changes")?, self.native.get_changes().into());
        assert_eq!(
            self.live.get("group-size")?,
            self.native.get_group_size().into()
        );
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn sync(&mut self, profile: i64, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_sync(profile), expected);
        assert_eq!(
            self.live.invoke("sync", &[profile.into()])?,
            Some(expected.into())
        );
        self.compare()
    }

    fn commit(&mut self, candidates: &[&str]) -> TestResult {
        let candidates = ids(candidates);
        assert!(self.native.invoke_commit(candidates.clone()));
        assert_eq!(
            self.live.invoke("commit", &[candidates.into()])?,
            Some(true.into())
        );
        self.compare()
    }

    fn save(&mut self) -> TestResult {
        assert!(self.native.invoke_save());
        assert_eq!(self.live.invoke("save", &[])?, Some(true.into()));
        self.compare()
    }

    fn recall(&mut self, expected: bool) -> TestResult {
        assert_eq!(self.native.invoke_recall(), expected);
        assert_eq!(self.live.invoke("recall", &[])?, Some(expected.into()));
        self.compare()
    }
}

#[test]
fn selection_order_and_model_row_keys_survive_catalog_and_selection_reorders() -> TestResult {
    let mut probe = Probe::new()?;
    probe.commit(&["c", "a", "c", "absent"])?;
    assert_eq!(probe.native.get_selected(), ids(&["c", "a"]));
    assert_eq!(probe.native.get_primary(), "c");
    let native_rows = probe.native.model_selection();
    let live_rows = probe.live.record_model("selection")?;
    let native_c = native_rows.row_key(0).ok_or("missing native row key")?;
    let live_c = live_rows.model().row_key(0).ok_or("missing live row key")?;
    probe.sync(1, true)?;
    probe.commit(&["c", "a"])?;
    assert_eq!(probe.native.get_changes(), 1);
    probe.commit(&["a", "c"])?;
    assert_eq!(probe.native.get_primary(), "a");
    assert_eq!(probe.native.get_changes(), 2);
    assert_eq!(probe.native.model_selection().row_key(1), Some(native_c));
    assert_eq!(
        probe.live.record_model("selection")?.model().row_key(1),
        Some(live_c)
    );
    Ok(())
}

#[test]
fn recalled_groups_prune_missing_and_disabled_units_without_reviving_them() -> TestResult {
    let mut probe = Probe::new()?;
    probe.commit(&["a", "b", "c"])?;
    probe.save()?;
    probe.commit(&["c"])?;
    probe.sync(3, false)?;
    assert_eq!(probe.native.get_group_size(), 3);
    probe.sync(2, true)?;
    assert_eq!(probe.native.get_group_size(), 2);
    assert_eq!(probe.native.get_changes(), 2);
    probe.sync(4, true)?;
    assert_eq!(probe.native.get_group_size(), 1);
    assert!(probe.native.get_selected().is_empty());
    probe.sync(0, true)?;
    probe.recall(true)?;
    assert_eq!(probe.native.get_selected(), ids(&["a"]));
    assert!(probe.native.invoke_forget());
    assert_eq!(probe.live.invoke("forget", &[])?, Some(true.into()));
    probe.recall(false)?;
    assert_eq!(probe.native.get_selected(), ids(&["a"]));
    Ok(())
}

#[test]
fn a_recalled_team_keeps_its_move_order_after_the_player_changes_selection() -> TestResult {
    let mut native = CrewRelay::new();
    let live = interpret("CrewRelay")?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let team = ids(&["Gamma", "Alpha"]);
    native.invoke_commit(team.clone());
    live.invoke("commit", &[team.into()])?;
    native.invoke_save();
    live.invoke("save", &[])?;

    let other = ids(&["Beta"]);
    native.invoke_commit(other.clone());
    live.invoke("commit", &[other.clone().into()])?;
    native.invoke_recall();
    live.invoke("recall", &[])?;
    assert_eq!(native.get_primary(), "Gamma");
    native.invoke_send();
    live.invoke("send", &[])?;
    assert_eq!(native.get_moves_issued(), 2);

    native.invoke_commit(other.clone());
    live.invoke("commit", &[other.into()])?;
    native.invoke_advance(1.0);
    live.invoke("advance", &[1.0_f64.into()])?;
    assert_eq!(native.get_alpha_position(), -0.65);
    assert_eq!(native.get_gamma_position(), -0.65);
    assert_eq!(native.get_beta_position(), -0.18);
    assert!(!native.get_moving());
    assert_eq!(native.get_selected(), ids(&["Beta"]));
    assert_eq!(live.get("selected")?, native.get_selected().into());
    assert_eq!(
        live.get("alpha-position")?,
        native.get_alpha_position().into()
    );
    assert_eq!(
        live.get("beta-position")?,
        native.get_beta_position().into()
    );
    assert_eq!(
        live.get("gamma-position")?,
        native.get_gamma_position().into()
    );
    assert_eq!(live.get("moves-issued")?, 2_i64.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}
