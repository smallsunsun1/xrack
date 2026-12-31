//! Planar simulation math shared by rig poses, fracture and water impulses.
//! Native and WebAssembly single-precision math libraries can disagree
//! by one bit. Use the same arithmetic and round to scene precision once.

pub(crate) fn length([x, y]: [f32; 2]) -> f32 {
    // Squaring finite f32 values in f64 cannot overflow or underflow.
    // Unlike a platform hypotf this uses only basic IEEE operations.
    let (x, y) = (f64::from(x), f64::from(y));
    (x * x + y * y).sqrt() as f32
}

pub(crate) fn sin_cos(angle: f32) -> (f32, f32) {
    let (s, c) = f64::from(angle).sin_cos();
    (s as f32, c as f32)
}

pub(crate) fn heading([x, y]: [f32; 2]) -> f32 {
    f64::from(y).atan2(f64::from(x)) as f32
}

pub(crate) fn angle_delta(angle: f32) -> f32 {
    let (s, c) = f64::from(angle).sin_cos();
    s.atan2(c) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shard_launch_distances_round_once_on_native_and_web() {
        // The sixth and thirteenth shards of the Tidelight crate.
        for (center, bits) in [
            ([2194.1248, 466.9362], 0x42b7_4e8e),
            ([2125.179, 481.13284], 0x429d_eb72),
        ] {
            let [x, y] = center;
            assert_eq!(length([x - 2160., y - 552.]).to_bits(), bits);
        }
        assert_eq!(length([0., 0.]), 0.);
        assert_eq!(length([f32::MAX, 0.]), f32::MAX);
        assert_eq!(length([f32::MIN_POSITIVE, 0.]), f32::MIN_POSITIVE);
    }
}
