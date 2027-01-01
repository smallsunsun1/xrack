//! Only particle batches that cast shadows need a key. At a fixed instant
//! an edit to the authored emitter, affector or model may move a caster.
use xrack_runtime::{Node, fields::scene_view_3d, scene3d::ParticleInputs};

#[derive(Debug, PartialEq)]
pub(super) struct ParticleShadowKey {
    budget: u32,
    inputs: ParticleInputs,
    time: f64,
    layers: u64,
}

impl ParticleShadowKey {
    pub(super) fn capture(node: &Node, layers: u64) -> Self {
        Self {
            budget: super::super::particles::particle_budget(node),
            inputs: ParticleInputs::capture(node),
            time: node.field(scene_view_3d::PARTICLE_TIME).unwrap_or(0.),
            layers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use xrack_runtime::{
        ItemKind, PropertyId as Id,
        scene3d::{ParticleAffectorDefinition, ParticleEmitterDefinition, ParticleInstanceModel},
    };

    #[test]
    fn caster_inputs_invalidate_shadows_even_when_time_and_layer_are_unchanged() {
        let mut view = Node::new(ItemKind::SceneView3D, None);
        let key = |n: &Node| ParticleShadowKey::capture(n, 3);
        let base = key(&view);
        let emitters = |rate| {
            Arc::from([ParticleEmitterDefinition {
                rate,
                ..Default::default()
            }
            .prepare(|_, _| None, |_, _, _| None, |_| None)
            .unwrap()])
        };
        let first: Arc<[_]> = emitters(1.);
        view.write_input(Id::PARTICLE_EMITTERS, first.clone());
        let emitting = key(&view);
        assert_ne!(base, emitting);
        view.write_input(Id::OPACITY, 0.5);
        assert_eq!(emitting, key(&view));
        let second: Arc<[_]> = emitters(2.);
        view.write_input(Id::PARTICLE_EMITTERS, second);
        assert_ne!(emitting, key(&view));
        view.write_input(Id::PARTICLE_EMITTERS, first);
        assert_eq!(emitting, key(&view));
        let gravity = ParticleAffectorDefinition {
            affector_kind: "gravity".into(),
            ..Default::default()
        }
        .prepare(|_, _| None, |_, _, _| None)
        .unwrap();
        view.write_input(Id::PARTICLE_AFFECTORS, Arc::<[_]>::from([gravity]));
        let influenced = key(&view);
        assert_ne!(emitting, influenced);
        view.write_input(
            Id::PARTICLE_INSTANCE_MODELS,
            Arc::<[ParticleInstanceModel]>::from([]),
        );
        assert_ne!(influenced, key(&view));
        assert_ne!(key(&view), ParticleShadowKey::capture(&view, 4));
    }
}
