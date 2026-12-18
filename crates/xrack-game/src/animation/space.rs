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
    #[inspect(label = "Center")]
    pub center: String,
    #[inspect(label = "Left")]
    pub left: String,
    #[inspect(label = "Right")]
    pub right: String,
    #[inspect(label = "Forward")]
    pub forward: String,
    #[inspect(label = "Back")]
    pub back: String,
    #[inspect(label = "Drive by world speed")]
    pub automatic: bool,
    #[inspect(label = "Full speed cm/s", min = 1, max = 100000)]
    pub speed: i32,
    #[inspect(label="Horizontal %",min=-100,max=100)]
    pub horizontal: i32,
    #[inspect(label="Vertical %",min=-100,max=100)]
    pub vertical: i32,
    #[inspect(label = "Custom sample")]
    pub points: Vec<BlendPoint>,
    /// A prefix-ordered full binary tree. Empty selects the existing blend space.
    #[inspect(label = "Blend tree")]
    pub tree: Vec<BlendNode>,
    /// Optional imported skeleton selector. The unmasked pose is the center clip.
    #[inspect(label = "Mask root bone")]
    pub mask_root: String,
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
            tree: Vec::new(),
            mask_root: String::new(),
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

#[derive(Clone, Copy, Debug, Default, Reflect, PartialEq, Eq)]
pub enum BlendAxis {
    #[default]
    Clip,
    Speed,
    Horizontal,
    Vertical,
    Weight,
}
#[derive(Clone, Debug, Reflect, PartialEq, Eq)]
pub struct BlendNode {
    pub axis: BlendAxis,
    pub clip: String,
    #[inspect(min=-100,max=100)]
    pub low: i32,
    #[inspect(min=-100,max=100)]
    pub high: i32,
    #[inspect(min = 0, max = 100)]
    pub weight: i32,
    #[inspect(min=-2400,max=2400)]
    pub layout_x: i32,
    #[inspect(min=-2400,max=2400)]
    pub layout_y: i32,
}
impl Default for BlendNode {
    fn default() -> Self {
        Self {
            axis: BlendAxis::Clip,
            clip: String::new(),
            low: 0,
            high: 100,
            weight: 50,
            layout_x: 0,
            layout_y: 0,
        }
    }
}
impl BlendNode {
    pub fn clip(name: impl Into<String>) -> Self {
        Self {
            clip: name.into(),
            ..Default::default()
        }
    }
    pub fn ratio(&self, input: [f64; 2]) -> f64 {
        let [x, y] = input;
        let v = match self.axis {
            BlendAxis::Clip => return 0.,
            BlendAxis::Weight => return f64::from(self.weight) / 100.,
            BlendAxis::Speed => x.hypot(y),
            BlendAxis::Horizontal => x,
            BlendAxis::Vertical => y,
        };
        ((v * 100. - f64::from(self.low)) / (f64::from(self.high) - f64::from(self.low)))
            .clamp(0., 1.)
    }
}
/// Per-node contribution and depth, in the authored order. The same
/// evaluator drives the editor meters and runtime clip weights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contribution {
    pub depth: usize,
    pub weight: f64,
}
impl BlendSpace {
    pub const MAX_TREE_NODES: usize = 15;
    pub fn branch_range(&self, slot: usize) -> Result<std::ops::Range<usize>, &'static str> {
        let nodes = self.contributions([0., 0.])?;
        let depth = nodes.get(slot).ok_or("Node not found")?.depth;
        let end = nodes
            .iter()
            .enumerate()
            .skip(slot + 1)
            .find(|(_, p)| p.depth <= depth)
            .map_or(nodes.len(), |(i, _)| i);
        Ok(slot..end)
    }
    /// Rewire two independent child ports without invalidating the prefix tree.
    pub fn swap_branches(&mut self, first: usize, second: usize) -> Result<(), &'static str> {
        let a = self.branch_range(first.min(second))?;
        let b = self.branch_range(first.max(second))?;
        if a.end > b.start {
            return Err("Cannot swap a subtree with itself or an ancestor");
        }
        let mut nodes = self.tree.clone();
        let x = nodes[a.clone()].to_vec();
        let y = nodes[b.clone()].to_vec();
        nodes.splice(b, x);
        nodes.splice(a, y);
        self.tree = nodes;
        Ok(())
    }
    pub fn contributions(&self, input: [f64; 2]) -> Result<Vec<Contribution>, &'static str> {
        if self.tree.is_empty()
            || self.tree.len() > Self::MAX_TREE_NODES
            || !input.iter().all(|x| x.is_finite())
        {
            return Err("Blend trees require 1 to 15 nodes and finite inputs");
        }
        let mut todo = vec![Contribution {
            depth: 0,
            weight: 1.,
        }];
        let mut out = Vec::with_capacity(self.tree.len());
        for node in &self.tree {
            let p = todo.pop().ok_or("Disconnected blend tree node")?;
            out.push(p);
            if node.axis == BlendAxis::Clip {
                if node.clip.trim().is_empty() {
                    return Err("Missing blend tree clip");
                }
            } else {
                if node.low >= node.high
                    || node.low < -100
                    || node.high > 100
                    || !(0..=100).contains(&node.weight)
                {
                    return Err("Invalid blend range");
                }
                let b = node.ratio(input);
                for k in [b, 1. - b] {
                    todo.push(Contribution {
                        depth: p.depth + 1,
                        weight: p.weight * k,
                    });
                }
            }
        }
        if !todo.is_empty() {
            return Err("Blend nodes require two children");
        }
        Ok(out)
    }
    /// Collect duplicate clips before converting normalized weights into
    /// sequential full-body blend factors.
    pub fn tree_clips(&self, input: [f64; 2]) -> Result<Vec<(&str, f64)>, &'static str> {
        let mut clips: Vec<(&str, f64)> = Vec::new();
        for (node, p) in self.tree.iter().zip(self.contributions(input)?) {
            if node.axis != BlendAxis::Clip || p.weight <= 0. {
                continue;
            }
            if let Some(entry) = clips.iter_mut().find(|(name, _)| *name == node.clip) {
                entry.1 += p.weight;
            } else {
                clips.push((&node.clip, p.weight));
            }
        }
        Ok(clips)
    }
}
#[test]
fn nested_weights_conserve_motion_and_reject_partial_trees() {
    use BlendAxis::*;
    let mut s = BlendSpace {
        tree: vec![
            BlendNode {
                axis: Speed,
                ..Default::default()
            },
            BlendNode::clip("Idle"),
            BlendNode {
                axis: Horizontal,
                low: -100,
                ..Default::default()
            },
            BlendNode::clip("Left"),
            BlendNode::clip("Right"),
        ],
        ..Default::default()
    };
    assert_eq!(
        s.tree_clips([0.5, 0.]).unwrap(),
        [("Idle", 0.5), ("Left", 0.125), ("Right", 0.375)]
    );
    s.tree[4].clip = "Left".to_owned();
    assert_eq!(
        s.tree_clips([0.5, 0.]).unwrap(),
        [("Idle", 0.5), ("Left", 0.5)]
    );
    s.tree.pop();
    assert!(s.tree_clips([0., 0.]).is_err());
    assert!(s.tree_clips([f64::NAN, 0.]).is_err());
}

/// Optional blend overrides keyed by stable MotionGraph node IDs.
#[derive(Component, Reflect, Clone, Default, Debug, PartialEq, Eq)]
pub struct StateBlends {
    pub entries: Vec<StateBlend>,
}
#[derive(Reflect, Clone, Default, Debug, PartialEq, Eq)]
pub struct StateBlend {
    pub node: u32,
    pub space: BlendSpace,
}
impl StateBlends {
    pub fn get(&self, node: u32) -> Option<&BlendSpace> {
        self.entries
            .iter()
            .find(|b| b.node == node)
            .map(|b| &b.space)
    }
    pub fn validate(&self, graph: &crate::graph::MotionGraph) -> Result<(), &'static str> {
        let mut used = std::collections::BTreeSet::new();
        for b in &self.entries {
            if !used.insert(b.node)
                || !matches!(
                    graph.graph.node(b.node).map(|n| &n.kind),
                    Some(crate::graph::NodeKind::State { .. })
                )
            {
                return Err("Animation blend references a missing or duplicate state");
            }
            if !b.space.tree.is_empty() {
                b.space.contributions([0., 0.])?;
            }
        }
        Ok(())
    }
}
