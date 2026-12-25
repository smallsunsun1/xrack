use ember_ui::Emberwatch;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
fn game() -> Result<(Emberwatch, Instance)> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("game.xr"),
        "examples/emberwatch/game.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("Emberwatch")?;
    let mut a = Emberwatch::new();
    a.set_realtime(false);
    live.set("realtime", Value::Bool(false))?;
    Ok((a, live))
}
fn check(a: &Emberwatch, b: &Instance) -> Result {
    for (name, n) in [
        ("phase", a.get_phase()),
        ("life", a.get_life()),
        ("wave", a.get_wave()),
        ("coins", a.get_coins()),
        ("shards", a.get_shards()),
        ("tonics", a.get_tonics()),
        ("foe", a.get_foe()),
        ("ticks", a.get_ticks()),
        ("hero-x", a.get_hero_x()),
        ("pz", a.get_pz()),
        ("ex", a.get_ex()),
        ("ez", a.get_ez()),
        ("chain", a.get_chain()),
        ("ward", a.get_ward()),
        ("roll", a.get_roll()),
        ("windup", a.get_windup()),
    ] {
        assert_eq!(
            b.get(name)?,
            Value::Int(n),
            "{name} at {} in wave {}",
            a.get_ticks(),
            a.get_wave()
        );
    }
    assert_eq!(b.get("equipped")?, Value::Bool(a.get_equipped()));
    assert_eq!(b.take_error(), None);
    Ok(())
}
fn step(a: &mut Emberwatch, b: &Instance, x: i64, z: i64, action: i64) -> Result {
    a.invoke_advance(x, z, action);
    b.invoke(
        "advance",
        &[Value::Int(x), Value::Int(z), Value::Int(action)],
    )?;
    check(a, b)
}
#[test]
fn two_patrols_upgrade_cold_restore_and_boss() -> Result {
    let (mut a, mut b) = game()?;
    for wave in 1..=3 {
        a.invoke_enter();
        b.invoke("enter", &[])?;
        check(&a, &b)?;
        assert_eq!(a.get_wave(), wave);
        for _ in 0..360 {
            if a.get_phase() != 1 {
                break;
            }
            let dx = a.get_ex() - a.get_hero_x();
            let dz = a.get_ez() - a.get_pz();
            let range = dx.abs() + dz.abs();
            let action = if range > 16 {
                0
            } else if a.get_focus() == 0 {
                3
            } else {
                1
            };
            step(
                &mut a,
                &b,
                if range > 9 { dx.signum() } else { 0 },
                if range > 9 { dz.signum() } else { 0 },
                action,
            )?;
        }
        assert_eq!(a.get_foe(), 0);
        if wave == 1 {
            a.invoke_forge();
            b.invoke("forge", &[])?;
            assert!(a.get_equipped());
            assert_eq!(a.get_coins(), 0);
        }
        if wave == 2 {
            assert!(a.invoke_save());
            assert_eq!(b.invoke("save", &[])?, Some(Value::Bool(true)));
            let saved = a.get_checkpoint();
            assert_eq!(b.get("checkpoint")?, Value::IntList(saved.clone()));
            (a, b) = game()?;
            a.set_checkpoint(saved.clone());
            b.set("checkpoint", Value::IntList(saved))?;
            assert!(a.invoke_resume());
            assert_eq!(b.invoke("resume", &[])?, Some(Value::Bool(true)));
            check(&a, &b)?;
            assert!(a.get_equipped());
        }
    }
    assert_eq!((a.get_shards(), a.get_phase(), a.get_coins()), (2, 3, 16));
    assert_eq!((a.get_arc(), a.get_chain(), a.get_ward()), (0, 0, 0));
    Ok(())
}
#[test]
fn dodge_pause_and_corrupt_save_do_not_mutate_the_wrong_session() -> Result {
    let (mut a, b) = game()?;
    a.invoke_enter();
    b.invoke("enter", &[])?;
    step(&mut a, &b, 1, 0, 2)?;
    assert_eq!(a.get_hero_x(), 3);
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    step(&mut a, &b, 1, 1, 1)?;
    assert_eq!(a.get_ticks(), 1);
    for bad in [
        vec![],
        vec![1, 2, 20, 99, 1, 1, 0],
        vec![1, 1, 8, 90, 0, 1, 0],
        vec![1, 1, 8, 90, 0, 0, 2],
    ] {
        a.set_checkpoint(bad.clone());
        b.set("checkpoint", Value::IntList(bad))?;
        assert!(!a.invoke_resume());
        assert_eq!(b.invoke("resume", &[])?, Some(Value::Bool(false)));
        check(&a, &b)?;
    }
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    for _ in 0..590 {
        step(&mut a, &b, 0, 0, 0)?;
        if a.get_phase() == 4 {
            break;
        }
    }
    assert_eq!(a.get_phase(), 4);
    Ok(())
}

mod simulation;
#[test]
fn automatic_matches_replay_and_find_first_divergence() -> Result {
    let mut run = simulation::simulate(1, true, true)?;
    simulation::replay(&run)?;
    assert_eq!(run.last().unwrap().1[0], 3);
    run[3].1[4] += 1;
    assert!(
        simulation::replay(&run)
            .unwrap_err()
            .to_string()
            .contains("command 4")
    );
    assert!(simulation::run(&["--unknown".into()]).is_err());
    Ok(())
}

#[test]
fn pack_preserves_potions_and_equipment_across_cold_start() -> Result {
    let (mut a, b) = game()?;
    let data = vec![1, 1, 0, 65, 1, 1, 1];
    a.set_checkpoint(data.clone());
    b.set("checkpoint", Value::IntList(data))?;
    a.invoke_resume();
    a.invoke_enter();
    a.invoke_toggle_pause();
    a.invoke_drink();
    a.invoke_drink();
    a.invoke_forge();
    for call in ["resume", "enter", "toggle-pause", "drink", "drink", "forge"] {
        b.invoke(call, &[])?;
    }
    check(&a, &b)?;
    assert_eq!(
        (a.get_life(), a.get_tonics(), a.get_equipped()),
        (90, 0, false)
    );
    Ok(())
}
