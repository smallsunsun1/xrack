use super::RefractionChannels;

#[test]
fn dispersion_scales_rgb_ior_and_clamps_extreme_red_indices() {
    let rgb = RefractionChannels::new(1.6, 16.0);
    let expected = [1.36_f32, 1.6, 1.84].map(f32::recip);
    assert!(rgb.dispersive());
    assert!(
        rgb.inverse_ior
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
    assert!(rgb.blur_scale[0] < rgb.blur_scale[2]);

    for (ior, dispersion) in [(0.0, 10.0), (1.0, 10.0), (1.5, 0.0)] {
        let channels = RefractionChannels::new(ior, dispersion);
        assert!(!channels.dispersive());
        let expected = if ior == 0.0 { 0.0 } else { ior.recip() };
        assert_eq!(channels.inverse_ior, [expected; 3]);
    }
    let extreme = RefractionChannels::new(f32::MAX, f32::MAX);
    assert_eq!(extreme.inverse_ior[0], 1.0);
    assert!(
        extreme
            .inverse_ior
            .into_iter()
            .all(|ior| (0.0..=1.0).contains(&ior))
    );
    assert_eq!(extreme.blur_scale[2], 1.0);
}
