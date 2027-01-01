use super::{AnalysisCost, DirectPaintCost};
use std::time::Duration;

#[test]
fn brief_analysis_spikes_keep_a_valid_backing() {
    let mut cost = AnalysisCost::default();
    let saved = Duration::from_micros(500);
    let transfer = Duration::from_micros(215);
    let steady = Duration::from_micros(40);
    let stalled = Duration::from_millis(8);

    assert!(cost.worthwhile(saved, transfer, steady, false));
    for _ in 0..3 {
        assert!(cost.worthwhile(saved, transfer, stalled, true));
    }
    assert!(cost.worthwhile(saved, transfer, steady, true));
    for _ in 0..3 {
        assert!(cost.worthwhile(saved, transfer, stalled, true));
    }
    assert!(!cost.worthwhile(saved, transfer, stalled, true));
    assert!(!AnalysisCost::default().worthwhile(saved, transfer, stalled, false));
}

#[test]
fn small_direct_patches_can_be_measured_without_relaxing_shader_blits() {
    let mut state = super::WindowDamageState::default();
    let transfer = Duration::from_micros(50);
    state.direct.typical = Duration::from_micros(65);
    assert!(state.can_analyze(transfer, true));
    assert!(!state.can_analyze(transfer, false));
    state.direct.typical = Duration::from_micros(45);
    assert!(!state.can_analyze(transfer, true));
    state.defer_analysis();
    state.direct.typical = Duration::from_micros(200);
    assert!(!state.can_analyze(transfer, true));
}

#[test]
fn direct_cost_samples_are_closer_until_the_estimate_is_ready() {
    let mut direct = DirectPaintCost::default();
    let draw = Duration::from_micros(500);
    let mut samples = Vec::new();
    for frame in 0..17 {
        if direct.start_sample().is_some() {
            samples.push(frame);
            direct.observe(draw);
        }
        assert_eq!(
            direct.typical,
            if frame < 8 { Duration::ZERO } else { draw }
        );
    }
    assert_eq!(samples, [0, 4, 8, 16]);
}
