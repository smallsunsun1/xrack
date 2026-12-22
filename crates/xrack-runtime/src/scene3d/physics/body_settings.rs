//! Live material and participation settings for authored physics bodies.

use rapier3d::prelude::{Group, InteractionGroups, InteractionTestMode, MassProperties};

use super::{Simulation, materials::Material};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::scene3d) struct BodySettings {
    pub material: Option<[f64; 3]>,
    pub filter: Option<(i64, i64)>,
    pub simulation_enabled: Option<bool>,
    pub contact_reports: Option<(bool, bool)>,
    pub trigger_reports: Option<(bool, bool)>,
}

pub(super) struct PreparedBodySettings {
    material: Option<Material>,
    groups: Option<InteractionGroups>,
    simulation_enabled: Option<bool>,
    contact_reports: Option<(bool, bool)>,
    trigger_reports: Option<(bool, bool)>,
}

impl BodySettings {
    pub(super) fn prepare(self) -> Option<PreparedBodySettings> {
        let material = match self.material {
            Some(material) => Some(Material::new(material)?),
            None => None,
        };
        let groups = match self.filter {
            Some((group, ignore_groups)) => Some(collision_filter(group, ignore_groups)?),
            None => None,
        };
        Some(PreparedBodySettings {
            material,
            groups,
            simulation_enabled: self.simulation_enabled,
            contact_reports: self.contact_reports,
            trigger_reports: self.trigger_reports,
        })
    }
}

impl PreparedBodySettings {
    pub(super) fn apply(self, simulation: &mut Simulation, body: i64) -> Option<bool> {
        let mut changed = false;
        if let Some(material) = self.material {
            changed |= simulation.apply_material(body, material)?;
        }
        if let Some(groups) = self.groups {
            changed |= simulation.apply_collision_filter(body, groups)?;
        }
        if let Some(enabled) = self.simulation_enabled {
            changed |= simulation.apply_simulation_enabled(body, enabled)?;
        }
        if let Some((send, receive)) = self.contact_reports {
            changed |= simulation.configure_contact_reports(body, send, receive)?;
        }
        if let Some((send, receive)) = self.trigger_reports {
            simulation.triggers.configure_reports(body, send, receive);
        }
        Some(changed)
    }
}

pub(super) fn collision_filter(group: i64, ignore_groups: i64) -> Option<InteractionGroups> {
    let group = 1_u32.checked_shl(u32::try_from(group).ok()?)?;
    let ignored = u32::try_from(ignore_groups).ok()?;
    Some(layers(group, !ignored))
}

pub(super) fn layers(memberships: u32, mask: u32) -> InteractionGroups {
    InteractionGroups::new(
        Group::from_bits_retain(memberships),
        Group::from_bits_retain(mask),
        InteractionTestMode::And,
    )
}

impl Simulation {
    pub(super) fn apply_collision_filter(
        &mut self,
        body: i64,
        groups: InteractionGroups,
    ) -> Option<bool> {
        let handle = *self.bodies.get(&body)?;
        let rigid = self.world.bodies.get(handle)?;
        let mut changed = false;
        for &handle in rigid.colliders() {
            if let Some(collider) = self.world.colliders.get_mut(handle)
                && collider.collision_groups() != groups
            {
                collider.set_collision_groups(groups);
                changed = true;
            }
        }
        self.query_changed |= changed;
        Some(changed)
    }

    fn apply_simulation_enabled(&mut self, body: i64, enabled: bool) -> Option<bool> {
        let handle = *self.bodies.get(&body)?;
        let rigid = self.world.bodies.get_mut(handle)?;
        if rigid.is_enabled() == enabled {
            return Some(false);
        }
        // Rapier excludes disabled colliders from mass calculation. While paused,
        // keep the aggregate on the body so mass reads and later edits still work.
        let carried_mass = if enabled {
            MassProperties::default()
        } else {
            rigid.mass_properties().local_mprops
        };
        rigid.set_enabled(enabled);
        rigid.set_additional_mass_properties(carried_mass, false);
        for &handle in rigid.colliders() {
            if let Some(collider) = self.world.colliders.get_mut(handle) {
                collider.set_enabled(enabled);
            }
        }
        rigid.recompute_mass_properties_from_colliders(&self.world.colliders);
        self.invalidate_query_bvh();
        Some(true)
    }
}
