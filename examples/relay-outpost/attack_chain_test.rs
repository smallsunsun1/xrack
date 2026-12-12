use attack_chain_probe_ui::AttackChainProbe;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Chain {
    aot: AttackChainProbe,
    live: Instance,
}

impl Chain {
    fn new() -> TestResult<Self> {
        let path = "examples/relay-outpost/attack-chain-probe.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("attack-chain-probe.xr"),
            path,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
        let mut chain = Self {
            aot: AttackChainProbe::new(),
            live: program.create("AttackChainProbe")?,
        };
        assert!(chain.aot.invoke_configure(false));
        chain.check("configure", &[false.into()], true)?;
        Ok(chain)
    }

    fn check(&self, callback: &str, args: &[HostValue], accepted: bool) -> TestResult {
        assert_eq!(
            self.live.invoke(callback, args)?,
            Some(accepted.into()),
            "{callback}"
        );
        for (name, state) in [
            ("ticket", self.aot.get_ticket().into()),
            ("age", self.aot.get_age().into()),
            ("move", self.aot.get_move().into()),
            ("queued", self.aot.get_queued().into()),
            ("confirmed", self.aot.get_confirmed().into()),
            ("starts", self.aot.get_starts().into()),
            ("hits", self.aot.get_hits().into()),
            ("opens", self.aot.get_opens().into()),
            ("closes", self.aot.get_closes().into()),
            ("phase", self.aot.get_phase().into()),
            ("marked-clip", self.aot.get_marked_clip().into()),
        ] {
            assert_eq!(self.live.get(name)?, state, "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(())
    }

    fn request(&mut self, command: &str, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_request(command.into()), accepted);
        self.check("request", &[command.to_owned().into()], accepted)
    }

    fn step(&mut self) -> TestResult {
        assert!(self.aot.invoke_step());
        self.check("step", &[], true)
    }

    fn marked() -> TestResult<Self> {
        let mut chain = Self::new()?;
        assert!(chain.aot.invoke_configure_marked());
        chain.check("configure-marked", &[], true)?;
        Ok(chain)
    }

    fn marker(
        &mut self,
        ticket: i64,
        clip: &str,
        name: &str,
        at: f64,
        accepted: bool,
    ) -> TestResult {
        assert_eq!(
            self.aot.invoke_marker(ticket, clip.into(), name.into(), at),
            accepted
        );
        self.check(
            "marker",
            &[
                ticket.into(),
                clip.to_owned().into(),
                name.to_owned().into(),
                at.into(),
            ],
            accepted,
        )
    }

    fn contact(&mut self, ticket: i64, accepted: bool) -> TestResult {
        assert_eq!(self.aot.invoke_contact(ticket), accepted);
        self.check("contact", &[ticket.into()], accepted)
    }
}

#[test]
fn a_buffer_expires_in_simulation_ticks_and_a_fresh_hit_can_still_chain() -> TestResult {
    let mut chain = Chain::new()?;
    chain.aot.set_buffer(1);
    chain.live.set("buffer", 1_i64.into())?;
    chain.request("heavy", false)?;
    chain.request("light", true)?;
    let jab = chain.aot.get_ticket();
    chain.step()?;
    chain.request("heavy", true)?;
    chain.request("unknown", false)?;
    assert!(!chain.aot.invoke_start("heavy".into()));
    chain.check("start", &["heavy".to_owned().into()], false)?;
    assert_eq!(chain.aot.get_queued(), "heavy");
    chain.step()?;
    chain.step()?;
    assert_eq!(chain.aot.get_age(), 3);
    assert_eq!(chain.aot.get_queued(), "");
    chain.contact(jab, true)?;
    assert!(chain.aot.get_confirmed());
    chain.request("heavy", true)?;
    chain.step()?;
    let surge = chain.aot.get_ticket();
    assert_ne!(jab, surge);
    assert_eq!(chain.aot.get_move(), "surge");
    assert_eq!(chain.aot.get_age(), 0);
    assert!(!chain.aot.get_confirmed());
    chain.contact(jab, false)?;
    chain.contact(surge, true)?;
    chain.contact(surge, false)?;
    assert_eq!(chain.aot.get_hits(), 2);
    assert!(!chain.aot.invoke_cancel(jab));
    chain.check("cancel", &[jab.into()], false)?;
    assert_eq!(chain.aot.get_ticket(), surge);
    Ok(())
}

#[test]
fn a_confirmed_link_remains_valid_on_its_last_tick_but_cancel_clears_it() -> TestResult {
    let mut chain = Chain::new()?;
    assert!(!chain.aot.invoke_configure(true));
    chain.check("configure", &[true.into()], false)?;
    chain.request("light", true)?;
    let ticket = chain.aot.get_ticket();
    chain.step()?;
    chain.contact(ticket, true)?;
    for _ in 0..3 {
        chain.step()?;
    }
    assert_eq!(chain.aot.get_age(), 4);
    chain.request("heavy", true)?;
    assert!(chain.aot.invoke_cancel(ticket));
    chain.check("cancel", &[ticket.into()], true)?;
    assert_eq!(chain.aot.get_queued(), "");
    assert_eq!(chain.aot.get_ticket(), 0);

    chain.request("light", true)?;
    let next = chain.aot.get_ticket();
    assert!(!chain.aot.invoke_confirm(ticket));
    chain.check("confirm", &[ticket.into()], false)?;
    chain.step()?;
    chain.contact(next, true)?;
    for _ in 0..3 {
        chain.step()?;
    }
    chain.request("heavy", true)?;
    chain.step()?;
    assert_eq!(chain.aot.get_move(), "surge");
    assert_eq!(chain.aot.get_starts(), 3);
    Ok(())
}

#[test]
fn a_missed_confirm_disposes_the_queued_follow_up() -> TestResult {
    let mut chain = Chain::new()?;
    chain.request("light", true)?;
    chain.request("heavy", true)?;
    for _ in 0..7 {
        chain.step()?;
    }
    assert_eq!(chain.aot.get_ticket(), 0);
    assert_eq!(chain.aot.get_queued(), "");
    assert_eq!(chain.aot.get_starts(), 1);
    Ok(())
}

#[test]
fn marked_links_require_the_current_playback_and_a_confirmed_hit() -> TestResult {
    let mut chain = Chain::marked()?;
    chain.request("light", true)?;
    let first = chain.aot.get_ticket();
    assert_eq!(chain.aot.get_marked_clip(), "swing");
    chain.request("heavy", true)?;
    chain.marker(first, "different-clip", "hit-on", 0.1, false)?;
    chain.marker(first, "swing", "chain-open", 0.3, true)?;
    chain.step()?;
    assert_eq!(chain.aot.get_move(), "jab");
    assert_eq!(chain.aot.get_age(), 1);
    chain.marker(first, "swing", "hit-on", 0.2, false)?;
    assert_eq!(chain.aot.get_phase(), "Windup");
    chain.marker(first, "swing", "hit-on", 0.3, true)?;
    assert_eq!(chain.aot.get_opens(), 1);
    chain.contact(first, true)?;
    chain.step()?;

    let second = chain.aot.get_ticket();
    assert_ne!(first, second);
    assert_eq!(chain.aot.get_move(), "surge");
    assert_eq!(chain.aot.get_marked_clip(), "swing");
    assert_eq!(chain.aot.get_age(), 0);
    chain.marker(first, "swing", "hit-on", 0.4, false)?;
    assert!(!chain.aot.invoke_finished(first, "swing".into()));
    chain.check(
        "finished",
        &[first.into(), "swing".to_owned().into()],
        false,
    )?;
    chain.contact(second, false)?;
    chain.marker(second, "swing", "hit-on", 0.1, true)?;
    chain.contact(second, true)?;
    assert_eq!(chain.aot.get_hits(), 2);
    Ok(())
}

#[test]
fn closing_a_marker_window_before_the_simulation_step_discards_the_link() -> TestResult {
    let mut chain = Chain::marked()?;
    chain.request("light", true)?;
    let ticket = chain.aot.get_ticket();
    chain.marker(ticket, "swing", "hit-on", 0.1, true)?;
    chain.contact(ticket, true)?;
    chain.request("heavy", true)?;
    chain.marker(ticket, "swing", "chain-open", 0.3, true)?;
    chain.marker(ticket, "swing", "chain-close", 0.3, true)?;
    chain.marker(ticket, "swing", "hit-off", 0.3, true)?;
    assert_eq!(chain.aot.get_queued(), "");
    assert_eq!(chain.aot.get_closes(), 1);
    chain.marker(ticket, "swing", "chain-open", 0.4, true)?;
    chain.request("heavy", false)?;
    chain.step()?;
    assert_eq!(chain.aot.get_starts(), 1);
    assert!(chain.aot.invoke_finished(ticket, "swing".into()));
    chain.check(
        "finished",
        &[ticket.into(), "swing".to_owned().into()],
        true,
    )?;
    assert_eq!(chain.aot.get_ticket(), 0);
    assert_eq!(chain.aot.get_marked_clip(), "");
    Ok(())
}
