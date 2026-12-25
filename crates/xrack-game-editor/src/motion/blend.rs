//! Per-instance animation phase and masked clip weighting for preview,
//! headless play, and the installed player. Cache only triangulations.
use xrack_game::{
    animation::{
        Animator, BlendSpace, LayerMode, LayerSample, Player, Pose, SpaceSample, StateBlends,
        Triangulation,
    },
    graph::MotionGraph,
    transform::GlobalTransform,
};
use xrack_runtime::scene3d::MeshAsset3D;

#[derive(Default)]
pub struct SpaceMix {
    pub layers: Vec<LayerSample>,
    pub center: String,
    pub side: String,
    pub vertical: String,
    pub base_length: f64,
    pub base_time: f64,
    pub side_length: f64,
    pub side_time: f64,
    pub side_weight: f64,
    pub vertical_length: f64,
    pub vertical_time: f64,
    pub vertical_weight: f64,
    pub x: f64,
    pub y: f64,
}
pub fn layers(mix: Option<&SpaceMix>, overlays: Vec<LayerSample>) -> Vec<LayerSample> {
    let mut layers = mix.map(|m| m.layers.clone()).unwrap_or_default();
    if layers.is_empty()
        && let Some(m) = mix.filter(|m| m.vertical_weight > 0.)
    {
        layers.push(LayerSample {
            clip: m.vertical.clone(),
            time: m.vertical_time,
            looping: true,
            weight: m.vertical_weight,
            mode: LayerMode::Blend,
            root: String::new(),
        });
    }
    layers.extend(
        overlays
            .into_iter()
            .take(16usize.saturating_sub(layers.len())),
    );
    layers
}
pub(crate) fn mix(
    mesh: &MeshAsset3D,
    p: SpaceSample<'_>,
    seconds: f64,
    reference: &str,
) -> SpaceMix {
    let [center, side, vertical] = p.clips;
    let [side_weight, vertical_weight] = p.factors();
    let [base_length, dx, dy] = p.clips.map(|n| mesh.animation_duration(n));
    let duration = mesh.animation_duration(reference);
    let phase = if duration > 0. {
        seconds.rem_euclid(duration) / duration
    } else {
        0.
    };
    SpaceMix {
        layers: Default::default(),
        center: center.into(),
        base_length,
        base_time: base_length * phase,
        side: side.into(),
        vertical: vertical.into(),
        side_weight,
        vertical_weight,
        side_length: dx,
        vertical_length: dy,
        side_time: dx * phase,
        vertical_time: dy * phase,
        x: p.position[0],
        y: p.position[1],
    }
}

pub(crate) fn tree_mix(
    mesh: &MeshAsset3D,
    space: &BlendSpace,
    input: [f64; 2],
    seconds: Option<f64>,
) -> Option<SpaceMix> {
    let clips = space.tree_clips(input).ok()?;
    let &(first, mut total) = clips.first()?;
    let period = mesh.animation_duration(&space.center).max(0.001);
    // Preview stores durations. The .xr clock samples these at its current phase.
    let phase = seconds.map_or(1., |t| t.rem_euclid(period) / period);
    if !space.mask_root.is_empty() {
        // Keep the center clip on unmasked bones. The first layer starts
        // with unit weight inside the mask, then use cumulative weights.
        let mut sum = 0.;
        let mut layers = Vec::new();
        for (clip, w) in clips {
            sum += w;
            layers.push(LayerSample {
                clip: clip.into(),
                time: mesh.animation_duration(clip) * phase,
                weight: w / sum,
                looping: true,
                mode: LayerMode::Override,
                root: space.mask_root.clone(),
            });
        }
        return Some(SpaceMix {
            center: space.center.clone(),
            base_length: period,
            base_time: phase * period,
            x: input[0],
            y: input[1],
            layers,
            ..Default::default()
        });
    }
    let mut out = SpaceMix {
        center: first.into(),
        base_length: mesh.animation_duration(first),
        x: input[0],
        y: input[1],
        ..Default::default()
    };
    out.base_time = phase * out.base_length;
    let mut layers = vec![];
    for (i, &(clip, w)) in clips.iter().enumerate().skip(1) {
        total += w;
        let weight = w / total;
        let duration = mesh.animation_duration(clip);
        if i == 1 {
            out.side = clip.into();
            out.side_length = duration;
            out.side_time = duration * phase;
            out.side_weight = weight;
        } else {
            layers.push(LayerSample {
                clip: clip.into(),
                time: duration * phase,
                weight,
                looping: true,
                mode: LayerMode::Blend,
                root: String::new(),
            });
        }
    }
    out.layers = layers;
    Some(out)
}
#[derive(Default)]
pub struct Grids(std::collections::BTreeMap<u32, Triangulation>);

pub fn playback(
    grids: &mut Grids,
    id: u32,
    mesh: &MeshAsset3D,
    world: &xrack_ecs::World,
    e: xrack_ecs::Entity,
    clock: xrack_game::FixedTime,
    seconds: f64,
) -> Option<SpaceMix> {
    if world.has::<xrack_game::melee::Swing>(e) {
        return None;
    }
    let player = world.get::<Player>(e)?;
    let dt = clock.delta.as_secs_f64();
    let fraction = (seconds / dt - clock.tick.saturating_sub(1) as f64).clamp(0., 1.);
    let lag = (1. - fraction) * dt;
    let states = world.get::<StateBlends>(e);
    let global = world.get::<BlendSpace>(e);
    let moving = matches!(player.state, Pose::Idle | Pose::Travel);
    if moving && let Some(root) = world.get::<xrack_game::motion::RootMotion>(e) {
        return Some(SpaceMix {
            center: root.clip.clone(),
            base_time: if clock.tick == 0 {
                0.
            } else {
                (f64::from(root.cursor_ms) * 0.001 - lag)
                    .rem_euclid((f64::from(root.duration_ms) * 0.001).max(0.001))
            },
            ..Default::default()
        });
    }
    if moving
        && states.and_then(|s| s.get(player.node)).is_none()
        && let Some(cursor) = world.get::<xrack_game::motion::MotionCursor>(e)
    {
        return Some(SpaceMix {
            center: cursor.clip.clone(),
            base_time: (cursor.time - lag).max(0.),
            ..Default::default()
        });
    }
    let lookup = |node, pose| {
        states
            .and_then(|s| s.get(node))
            .or_else(|| global.filter(|_| matches!(pose, Pose::Travel | Pose::Idle)))
    };
    let current = lookup(player.node, player.state);
    let previous = player
        .previous
        .and_then(|pose| lookup(player.prior_node, pose));
    if current.is_none() && previous.is_none() {
        return None;
    }
    let g = world.get::<GlobalTransform>(e)?;
    let now = g.current.origin();
    let old = g.sample(clock.tick, 0.).origin();

    let velocity = [(now.x - old.x) / dt, (old.z - now.z) / dt];
    let mut sample_space = |space: &BlendSpace, seconds: f64| -> Option<SpaceMix> {
        if !space.tree.is_empty() {
            return tree_mix(mesh, space, space.input(velocity), Some(seconds));
        }
        let sample = if space.points.is_empty() {
            space.sample(velocity)
        } else {
            if !grids.0.get(&id).is_some_and(|g| g.matches(&space.points)) {
                grids
                    .0
                    .insert(id, Triangulation::build(&space.points).ok()?);
            }
            grids
                .0
                .get(&id)?
                .sample(&space.points, space.input(velocity))?
        };
        Some(mix(mesh, sample, seconds, &space.center))
    };
    let graph = world.get::<MotionGraph>(e);
    let clips = player.sample_at(world.get::<Animator>(e)?, graph, clock.delta, fraction);
    let timed = |node, time| {
        if states.is_some_and(|s| s.get(node).is_some()) {
            time
        } else {
            seconds
        }
    };
    if clips.target.is_empty() || states.is_none() {
        return sample_space(current?, timed(player.node, clips.source_time));
    }
    let mut from = previous
        .and_then(|s| sample_space(s, timed(player.prior_node, clips.source_time)))
        .unwrap_or_else(|| SpaceMix {
            center: clips.source.into(),
            base_time: clips.source_time,
            ..Default::default()
        });
    let to = current
        .and_then(|s| sample_space(s, timed(player.node, clips.target_time)))
        .unwrap_or_else(|| SpaceMix {
            center: clips.target.into(),
            base_time: clips.target_time,
            ..Default::default()
        });
    crossfade(&mut from, to, clips.blend);
    Some(from)
}

// Fold the incoming full-body weights into the outgoing pose. A masked
// overlay only affects its subtree, so it must not dilute the base pose.
fn crossfade(from: &mut SpaceMix, to: SpaceMix, fade: f64) {
    fn layer(clip: String, time: f64, weight: f64) -> LayerSample {
        LayerSample {
            clip,
            time,
            weight,
            mode: LayerMode::Blend,
            looping: true,
            root: String::new(),
        }
    }
    let mut layers = std::mem::take(&mut from.layers);
    if from.vertical_weight > 0. {
        layers.push(layer(
            from.vertical.clone(),
            from.vertical_time,
            from.vertical_weight,
        ));
        from.vertical_weight = 0.;
    }
    let first = layers.len();
    layers.push(layer(to.center, to.base_time, 1.));
    if to.side_weight > 0. {
        layers.push(layer(to.side, to.side_time, to.side_weight));
    }
    if to.vertical_weight > 0. {
        layers.push(layer(to.vertical, to.vertical_time, to.vertical_weight));
    }
    layers.extend(to.layers);
    let mut remaining = fade;
    for s in layers[first..].iter_mut().rev() {
        if !s.root.is_empty() {
            s.weight *= fade;
            continue;
        }
        let contribution = s.weight * remaining;
        s.weight = contribution / (1. - fade + remaining).max(f64::EPSILON);
        remaining -= contribution;
    }
    from.layers = layers;
}
