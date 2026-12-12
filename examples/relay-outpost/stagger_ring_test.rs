use hit_reaction_probe_ui::HitReactionProbe;
use stagger_ring_ui::StaggerRing;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn load(path: &str, source: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    Ok(program.create(component)?)
}

fn observe(aot: &StaggerRing, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("response", aot.get_response().into()),
        ("guarding", aot.get_guarding().into()),
        ("guard-broken", aot.get_guard_broken().into()),
        ("front-facing", aot.get_front_facing().into()),
        ("flat-stamina", aot.get_flat_stamina().into()),
        ("depth-stamina", aot.get_depth_stamina().into()),
        ("parry-left", aot.get_parry_left().into()),
        ("depth-parry-left", aot.get_depth_parry_left().into()),
        ("flat-health", aot.get_flat_health().into()),
        ("depth-health", aot.get_depth_health().into()),
        ("flat-shield", aot.get_flat_shield().into()),
        ("depth-shield", aot.get_depth_shield().into()),
        ("flat-poise", aot.get_flat_poise().into()),
        ("depth-poise", aot.get_depth_poise().into()),
        ("stagger-left", aot.get_stagger_left().into()),
        ("depth-stagger-left", aot.get_depth_stagger_left().into()),
        ("stopped", aot.get_stopped().into()),
        ("controlled", aot.get_controlled().into()),
        ("defeated", aot.get_defeated().into()),
        ("unscaled-tick", aot.get_unscaled_tick().into()),
        ("simulation-tick", aot.get_simulation_tick().into()),
        ("depth-tick", aot.get_depth_tick().into()),
        ("flat-position", aot.get_flat_position().into()),
        ("depth-position", aot.get_depth_position().into()),
        ("flat-queued", aot.get_flat_queued().into()),
        ("depth-queued", aot.get_depth_queued().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(aot.get_flat_health(), aot.get_depth_health());
    assert_eq!(aot.get_flat_shield(), aot.get_depth_shield());
    assert_eq!(aot.get_flat_poise(), aot.get_depth_poise());
    assert_eq!(aot.get_stagger_left(), aot.get_depth_stagger_left());
    assert_eq!(aot.get_flat_stamina(), aot.get_depth_stamina());
    assert_eq!(aot.get_parry_left(), aot.get_depth_parry_left());
    assert_eq!(aot.get_simulation_tick(), aot.get_depth_tick());
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn frames(aot: &mut StaggerRing, live: &Instance, count: usize) -> TestResult {
    for _ in 0..count {
        aot.invoke_frame();
        live.invoke("frame", &[])?;
        observe(aot, live)?;
    }
    Ok(())
}

fn strike(aot: &mut StaggerRing, live: &Instance, heavy: bool) -> TestResult {
    aot.invoke_strike(heavy);
    live.invoke("strike", &[heavy.into()])?;
    observe(aot, live)
}

#[test]
fn shared_hit_reaction_respects_shield_protection_and_simulation_ticks() -> TestResult {
    let mut aot = StaggerRing::new();
    let live = load(
        "examples/relay-outpost/stagger-ring.xr",
        include_str!("stagger-ring.xr"),
        "StaggerRing",
    )?;
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    let spawn = aot.get_depth_position();
    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Shield absorbed");
    assert_eq!(aot.get_flat_poise(), 8);
    assert!(!aot.get_stopped());
    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Protected");
    assert_eq!(aot.get_flat_shield(), 1);

    frames(&mut aot, &live, 8)?;
    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Shield broken");
    assert!(aot.get_stopped());
    assert_eq!(aot.get_depth_queued().x, 0.5);
    let before = aot.get_simulation_tick();
    frames(&mut aot, &live, 5)?;
    assert!(!aot.get_stopped());
    assert_eq!(aot.get_depth_position(), spawn);
    assert_eq!(aot.get_simulation_tick(), before);
    assert_eq!(aot.get_depth_queued().x, 0.5);
    frames(&mut aot, &live, 1)?;
    assert_eq!(aot.get_depth_queued().x, 0.0);
    assert!(aot.get_depth_position().x > spawn.x);

    frames(&mut aot, &live, 7)?;
    strike(&mut aot, &live, true)?;
    assert_eq!(aot.get_response(), "Poise broken");
    assert_eq!(aot.get_stagger_left(), 18);
    assert_eq!(aot.get_depth_queued().x, 5.0);
    assert!(!aot.invoke_dash());
    assert_eq!(live.invoke("dash", &[])?, Some(false.into()));
    frames(&mut aot, &live, 9)?;
    assert_eq!(aot.get_stagger_left(), 18);
    frames(&mut aot, &live, 17)?;
    assert_eq!(aot.get_stagger_left(), 1);
    assert!(!aot.invoke_dash());
    assert_eq!(live.invoke("dash", &[])?, Some(false.into()));
    frames(&mut aot, &live, 1)?;
    assert!(aot.get_controlled());
    assert_eq!(aot.get_flat_poise(), 0);
    frames(&mut aot, &live, 18)?;
    assert_eq!(aot.get_flat_poise(), 8);

    strike(&mut aot, &live, true)?;
    assert!(aot.get_defeated());
    frames(&mut aot, &live, 120)?;
    assert!(!aot.get_controlled());
    assert!(aot.get_depth_position().x < 0.82);
    assert!(aot.get_flat_position().x.0 < 82.0);
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    observe(&aot, &live)?;
    assert!(aot.get_controlled());
    assert_eq!(aot.get_flat_poise(), 8);
    assert_eq!(aot.get_depth_position(), spawn);
    Ok(())
}

#[test]
fn combines_queued_impulses_and_recovers_only_after_stagger_ends() -> TestResult {
    let live = load(
        "examples/relay-outpost/hit-reaction-probe.xr",
        include_str!("hit-reaction-probe.xr"),
        "HitReactionProbe",
    )?;
    let mut aot = HitReactionProbe::new();
    for (x, poise, stagger, accepted) in [
        (4.0, 0, 0, true),
        (4.0, 0, 0, true),
        (-3.0, 8, 4, true),
        (1.0, i64::MIN, 0, false),
    ] {
        assert_eq!(aot.invoke_hit(x, 0.0, poise, stagger), accepted);
        assert_eq!(
            live.invoke("hit", &[x.into(), 0.0.into(), poise.into(), stagger.into()])?,
            Some(accepted.into())
        );
        assert_eq!(live.get("flat-queued")?, aot.get_flat_queued().into());
        assert_eq!(live.get("depth-queued")?, aot.get_depth_queued().into());
    }
    assert!((aot.get_flat_queued().x.0 - 200.0).abs() < 1e-9);
    assert!((aot.get_depth_queued().x - 2.0).abs() < 1e-9);
    for expected in [2.0, 0.0] {
        aot.invoke_consume();
        live.invoke("consume", &[])?;
        assert_eq!(live.get("depth-consumed")?, aot.get_depth_consumed().into());
        assert_eq!(live.get("flat-consumed")?, aot.get_flat_consumed().into());
        assert!((aot.get_depth_consumed().x - expected).abs() < 1e-9);
    }
    assert!(aot.invoke_advance(7));
    assert_eq!(live.invoke("advance", &[7_i64.into()])?, Some(true.into()));
    assert_eq!(live.get("controlled")?, true.into());
    assert_eq!(live.get("recovery")?, 3_i64.into());
    assert_eq!(aot.get_flat_poise(), 0);
    assert_eq!(aot.get_depth_poise(), 0);

    assert!(aot.invoke_advance(3));
    assert_eq!(live.invoke("advance", &[3_i64.into()])?, Some(true.into()));
    assert_eq!(aot.get_flat_poise(), 8);
    assert_eq!(aot.get_depth_poise(), 8);
    assert_eq!(live.get("flat-poise")?, 8_i64.into());
    assert_eq!(live.get("depth-poise")?, 8_i64.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn parry_block_and_guard_break_feed_the_same_game_outcomes() -> TestResult {
    let mut aot = StaggerRing::new();
    let live = load(
        "examples/relay-outpost/stagger-ring.xr",
        include_str!("stagger-ring.xr"),
        "StaggerRing",
    )?;
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(aot.invoke_toggle_guard());
    assert_eq!(live.invoke("toggle-guard", &[])?, Some(true.into()));

    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Parried");
    assert_eq!(aot.get_flat_stamina(), 5);
    assert_eq!(aot.get_flat_shield(), 2);
    assert_eq!(aot.get_depth_queued().x, 0.0);
    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Blocked");
    assert_eq!(aot.get_flat_stamina(), 3);
    assert_eq!(aot.get_flat_shield(), 2);

    aot.invoke_turn();
    live.invoke("turn", &[])?;
    strike(&mut aot, &live, false)?;
    assert_eq!(aot.get_response(), "Shield absorbed");
    assert_eq!(aot.get_flat_shield(), 1);
    assert_eq!(aot.get_flat_stamina(), 3);
    frames(&mut aot, &live, 8)?;

    aot.invoke_turn();
    live.invoke("turn", &[])?;
    strike(&mut aot, &live, true)?;
    assert_eq!(aot.get_response(), "Guard broken");
    assert_eq!(aot.get_flat_health(), 3);
    assert!(!aot.get_guarding());
    assert!(aot.get_guard_broken());
    assert_eq!(aot.get_depth_queued().x, 5.0);
    frames(&mut aot, &live, 9)?;
    assert!(aot.get_guard_broken());
    frames(&mut aot, &live, 18)?;
    assert!(!aot.get_guard_broken());
    assert_eq!(aot.get_flat_stamina(), 0);
    frames(&mut aot, &live, 14)?;
    assert_eq!(aot.get_flat_stamina(), 6);
    Ok(())
}
