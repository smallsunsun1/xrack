//! The authored lists survive animation reprojection and also identify
//! particle shadow casters. Sampling must never replace the source arrays.
use super::{ParticleEmitter, ParticleInstanceModel, affectors::ParticleAffector};
use crate::{Node, PropertyId, fields::scene_view_3d as fields};
use std::sync::Arc;

#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleInputs {
    emitters: Option<Arc<[ParticleEmitter]>>,
    affectors: Option<Arc<[ParticleAffector]>>,
    models: Option<Arc<[ParticleInstanceModel]>>,
}

impl ParticleInputs {
    pub fn capture(node: &Node) -> Self {
        Self {
            emitters: node.field(fields::PARTICLE_EMITTERS).cloned(),
            affectors: node.field(fields::PARTICLE_AFFECTORS).cloned(),
            models: node.field(fields::PARTICLE_INSTANCE_MODELS).cloned(),
        }
    }

    pub(in crate::scene3d) fn restore(&self, node: &mut Node) {
        node.restore_input(PropertyId::PARTICLE_EMITTERS, self.emitters.clone());
        node.restore_input(PropertyId::PARTICLE_AFFECTORS, self.affectors.clone());
        node.restore_input(PropertyId::PARTICLE_INSTANCE_MODELS, self.models.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Animation, ItemKind,
        scene3d::{Mesh3D, ParticleEmitterDefinition},
    };

    #[test]
    fn an_animated_view_restores_each_particle_projection_without_copying() {
        let emitter = ParticleEmitterDefinition {
            emitter_id: "smoke".into(),
            rate: 1.,
            ..Default::default()
        }
        .prepare(|_, _| None, |_, _, _| None, |_| None)
        .unwrap();
        let emitters = Arc::<[ParticleEmitter]>::from([emitter]);
        let affectors = Arc::<[ParticleAffector]>::from([]);
        let meshes = Arc::<[Mesh3D]>::from([Mesh3D::Box]);
        let models = Arc::<[ParticleInstanceModel]>::from([ParticleInstanceModel {
            emitter: "smoke".into(),
            meshes: meshes.clone(),
        }]);
        let mut child = Node::new(ItemKind::Node3D, None);
        child.set_animation("position", Animation::new(100, 0, Default::default()));
        let mut view = Node::builder(ItemKind::SceneView3D, None)
            .input(PropertyId::PARTICLE_EMITTERS, emitters.clone())
            .input(PropertyId::PARTICLE_AFFECTORS, affectors.clone())
            .input(PropertyId::PARTICLE_INSTANCE_MODELS, models.clone())
            .child(child)
            .build();
        let authored = ParticleInputs::capture(&view);
        view.prepare_spatial_view(false, |_| None, (|_| None, |_| None));
        let first = view.clone();
        for _ in 0..2 {
            view.remove_input(PropertyId::PARTICLE_EMITTERS);
            view.remove_input(PropertyId::PARTICLE_AFFECTORS);
            view.remove_input(PropertyId::PARTICLE_INSTANCE_MODELS);
            view.reproject_spatial_frame();
            // Preparing a frame consumes the model bindings and attaches the
            // meshes to the emitter. They must survive every resample exactly once.
            assert!(view.field(fields::PARTICLE_INSTANCE_MODELS).is_none());
            let active = view.field(fields::PARTICLE_EMITTERS).unwrap();
            assert_eq!(active.len(), 1);
            assert!(Arc::ptr_eq(
                &active[0].model.as_ref().unwrap().meshes,
                &meshes
            ));
            assert!(Arc::ptr_eq(
                view.field(fields::PARTICLE_AFFECTORS).unwrap(),
                &affectors
            ));
        }
        assert_eq!(
            ParticleInputs::capture(&first),
            ParticleInputs::capture(&view)
        );
        ParticleInputs::default().restore(&mut view);
        assert_eq!(ParticleInputs::capture(&view), ParticleInputs::default());
        assert_ne!(
            ParticleInputs::capture(&first),
            ParticleInputs::capture(&view)
        );
        authored.restore(&mut view);
        assert!(Arc::ptr_eq(
            view.field(fields::PARTICLE_EMITTERS).unwrap(),
            &emitters
        ));
        assert!(Arc::ptr_eq(
            view.field(fields::PARTICLE_INSTANCE_MODELS).unwrap(),
            &models
        ));
    }
}
