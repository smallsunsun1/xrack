//! Directional animation blending with a preset diamond and a custom mesh.
mod grid;
use super::{Component, Reflect};
pub use grid::Triangulation;

#[derive(Clone, Debug, Default, Reflect, PartialEq, Eq)]
pub struct BlendPoint {
    #[inspect(min=-100,max=100)]
    pub x: i32,
    #[inspect(min=-100,max=100)]
    pub y: i32,
    pub clip: String,
}
impl BlendPoint {
    fn position(&self) -> [i64; 2] {
        [self.x.into(), self.y.into()]
    }
}

#[derive(Component, Reflect, Clone, Debug, PartialEq, Eq)]
pub struct BlendSpace {
    #[inspect(label = "中心")]
    pub center: String,
    #[inspect(label = "左移")]
    pub left: String,
    #[inspect(label = "右移")]
    pub right: String,
    #[inspect(label = "前进")]
    pub forward: String,
    #[inspect(label = "后退")]
    pub back: String,
    #[inspect(label = "按世界速度驱动")]
    pub automatic: bool,
    #[inspect(label = "满速 cm/s", min = 1, max = 100000)]
    pub speed: i32,
    #[inspect(label="横向 %",min=-100,max=100)]
    pub horizontal: i32,
    #[inspect(label="纵向 %",min=-100,max=100)]
    pub vertical: i32,
    #[inspect(label = "自定义采样")]
    pub points: Vec<BlendPoint>,
}
impl Default for BlendSpace {
    fn default() -> Self {
        Self {
            center: "Idle".into(),
            left: "Travel".into(),
            right: "Travel".into(),
            forward: "Travel".into(),
            back: "Travel".into(),
            automatic: true,
            speed: 300,
            horizontal: 0,
            vertical: 0,
            points: Vec::new(),
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct SpaceSample<'a> {
    /// Center, horizontal and vertical clips, in that order.
    pub clips: [&'a str; 3],
    pub weights: [f64; 3],
    pub position: [f64; 2],
}
impl BlendSpace {
    pub fn clips(&self) -> [&str; 5] {
        [
            &self.center,
            &self.left,
            &self.right,
            &self.forward,
            &self.back,
        ]
    }
    pub fn input(&self, velocity: [f64; 2]) -> [f64; 2] {
        if self.automatic {
            velocity.map(|x| x * 100. / f64::from(self.speed.max(1)))
        } else {
            [
                f64::from(self.horizontal) / 100.,
                f64::from(self.vertical) / 100.,
            ]
        }
    }
    pub fn sample(&self, velocity: [f64; 2]) -> SpaceSample<'_> {
        self.at(self.input(velocity))
    }
    pub fn at(&self, [x, y]: [f64; 2]) -> SpaceSample<'_> {
        if !self.points.is_empty()
            && let Ok(grid) = Triangulation::build(&self.points)
            && let Some(sample) = grid.sample(&self.points, [x, y])
        {
            return sample;
        }
        let n = (x.abs() + y.abs()).max(1.);
        let [x, y] = if n.is_finite() && x.is_finite() && y.is_finite() {
            [x / n, y / n]
        } else {
            [0., 0.]
        };
        SpaceSample {
            clips: [
                &self.center,
                if x < 0. { &self.left } else { &self.right },
                if y < 0. { &self.back } else { &self.forward },
            ],
            weights: [(1. - x.abs() - y.abs()).max(0.), x.abs(), y.abs()],
            position: [x, y],
        }
    }
}
impl SpaceSample<'_> {
    /// Fade center to horizontal, then layer vertical over the result.
    pub fn factors(self) -> [f64; 2] {
        let [a, b, c] = self.weights;
        [if a + b > 0. { b / (a + b) } else { 0. }, c]
    }
}
#[test]
fn diamond_preserves_normalized_weights_and_clamps_speed() {
    let s = BlendSpace {
        left: "L".into(),
        forward: "F".into(),
        ..Default::default()
    };
    let p = s.sample([-0.75, 1.5]);
    assert_eq!(p.clips, ["Idle", "L", "F"]);
    assert_eq!(p.weights, [0.25, 0.25, 0.5]);
    assert_eq!(p.factors(), [0.5, 0.5]);
    assert_eq!(s.sample([0., 12.]).factors(), [0., 1.]);
    assert_eq!(s.sample([3., -3.]).position, [0.5, -0.5]);
    assert_eq!(s.at([f64::NAN, 1.]).weights, [1., 0., 0.]);
    for x in -20..=20 {
        for y in -20..=20 {
            let a = s.at([x as f64 / 10., y as f64 / 10.]);
            let [h, v] = a.factors();
            let actual = [(1. - v) * (1. - h), (1. - v) * h, v];
            assert!(
                actual
                    .into_iter()
                    .zip(a.weights)
                    .all(|(a, b)| (a - b).abs() < 1e-12)
            );
        }
    }
}
