use slope_relay_ui::SlopeRelay;

#[test]
fn the_planner_walks_both_slopes_in_both_directions_on_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/slope-relay.xr";
    let source = include_str!("slope-relay.xr");
    let prepared = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let live = xrack_interpreter::Program::from_module(&prepared.module)?.create("SlopeRelay")?;
    let mut native = SlopeRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;

    for (east, x, expected) in [(true, 420.0, [51, 54]), (false, 60.0, [54, 51])] {
        assert!(native.invoke_go(east));
        assert_eq!(live.invoke("go", &[east.into()])?, Some(true.into()));
        let mut slopes = Vec::new();
        let mut highest = 150.0_f64;
        for _ in 0..360 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            let position = native.get_position();
            highest = highest.min(position.y.0);
            let support = native.get_support();
            assert_eq!(live.get("position")?, position.into());
            assert_eq!(live.get("support")?, support.into());
            assert!(native.get_grounded());
            assert_eq!(live.get("grounded")?, true.into());
            if expected.contains(&support) && slopes.last() != Some(&support) {
                slopes.push(support);
            }
            if !native.get_moving() {
                break;
            }
        }
        assert!(native.get_arrived());
        assert_eq!(live.get("arrived")?, true.into());
        assert!((native.get_position().x.0 - x).abs() < 1e-6);
        assert!((highest - 118.0).abs() < 1e-6);
        assert_eq!(slopes, expected);
        assert_eq!(native.get_jumps(), 0);
        assert_eq!(live.get("jumps")?, 0_i64.into());
        assert_eq!(
            usize::try_from(native.get_walked_legs())?,
            native.model_route().snapshot().len()
        );
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}
