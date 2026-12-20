//! Spatial selections use world-space positions. Map selections use pixels.
//! Descendants follow a selected parent once. Only publish a valid result.
use super::{WorldMap, absolute, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementEdit {
    AlignX,
    AlignZ,
    DistributeX,
    DistributeZ,
    /// Rotate the selection's layout in the X/Z plane about the active root.
    QuarterTurn {
        clockwise: bool,
    },
    ScaleSpacing(u32),
    Snap(u32),
    Translate([i64; 2]),
    ParentToActive,
    Unparent,
}

impl WorldMap {
    fn selected_roots(&self, selected: &[u32]) -> io::Result<BTreeMap<u32, u32>> {
        let ids: BTreeSet<_> = selected.iter().copied().collect();
        if ids.is_empty() {
            return Err(invalid("empty selection"));
        }
        let mut owner = BTreeMap::new();
        for (key, _) in self.hierarchy() {
            if let Some(root) = self
                .scene
                .parent_id(key)
                .and_then(|p| owner.get(&p).copied())
            {
                owner.insert(key, root);
            } else if ids.contains(&key) {
                owner.insert(key, key);
            }
        }
        if ids.iter().any(|id| !owner.contains_key(id)) {
            return Err(invalid("unknown selection"));
        }
        Ok(owner)
    }

    /// Apply a world-space rotation, scale and displacement about a common
    /// pivot. Descendants follow their selected ancestor once. The entire
    /// transaction fails if a new local pose requires shear.
    pub fn transform_about_3d(
        &mut self,
        selected: &[u32],
        pivot: [f64; 3],
        change: crate::scene::SceneTransform,
    ) -> io::Result<()> {
        use crate::transform::LocalTransform;
        change.validate()?;
        if !pivot.iter().all(|v| v.is_finite()) {
            return Err(invalid("Invalid pivot"));
        }
        let roots = self.selected_roots(selected)?;
        let [x, y, z] = pivot;
        let transform = LocalTransform::at(-x, -y, -z)
            .0
            .then(change.matrix())
            .then(LocalTransform::at(x, y, z).0);
        let mut updates = vec![];
        for (id, root) in roots {
            if root != id {
                continue;
            }
            if self.transform3d(id)?.is_none() {
                return Err(invalid("Select spatial objects for a pivot transform"));
            }
            let world = self.world_pose(id)?.then(transform);
            updates.push((id, self.relative_pose(id, world, self.scene.parent_id(id))?));
        }
        self.set_transforms3d(&updates)
    }

    /// Move selected subtrees without quantizing the world displacement.
    /// Translating a complete prefab changes its instance frame, leaving
    /// template values and per-object overrides intact.
    pub fn translate_3d(&mut self, selected: &[u32], delta: [f64; 3]) -> io::Result<()> {
        let owners = self.selected_roots(selected)?;
        let shifts = owners
            .iter()
            .filter(|(id, root)| id == root)
            .map(|(&id, _)| (id, delta))
            .collect();
        self.move_spatial(&owners, shifts)
    }

    fn move_spatial(
        &mut self,
        owners: &BTreeMap<u32, u32>,
        mut shifts: BTreeMap<u32, [f64; 3]>,
    ) -> io::Result<()> {
        use xrack_runtime::scene3d::Vector3D;
        if shifts.values().flatten().any(|n| !n.is_finite()) {
            return Err(invalid("Expected finite movement"));
        }
        let mut next = self.clone();
        for instance in &mut next.scene.instances {
            let Some(old) = instance.translation() else {
                continue;
            };
            let Some(&first) = instance.members.first() else {
                continue;
            };
            let Some(&shift) = shifts.get(&first) else {
                continue;
            };
            if self.scene.parent_id(first).is_some()
                || !instance
                    .members
                    .iter()
                    .all(|id| owners.get(id).and_then(|root| shifts.get(root)) == Some(&shift))
            {
                continue;
            }
            instance.translation =
                Some(super::InstanceOffset::try_from(std::array::from_fn(|i| {
                    old[i] + shift[i]
                }))?);
            for key in &instance.members {
                shifts.remove(key);
            }
        }
        let mut updates = Vec::with_capacity(shifts.len());
        for (id, [x, y, z]) in shifts {
            let mut local = self
                .transform3d(id)?
                .ok_or_else(|| invalid("Select spatial objects for 3D movement"))?;
            let mut d = Vector3D::new(x, y, z);
            if let Some(parent) = self.scene.parent_id(id) {
                d = self
                    .world_pose(parent)?
                    .inverse()
                    .ok_or_else(|| invalid("Invalid parent basis"))?
                    .map_vector(d);
            }
            local.x += d.x;
            local.y += d.y;
            local.z += d.z;
            updates.push((id, local));
        }
        if updates.is_empty() {
            next.sync_anchors()?;
        } else {
            next.set_transforms3d(&updates)?;
        }
        next.validate()?;
        *self = next;
        Ok(())
    }

    fn arrange_spatial(
        &mut self,
        owner: &BTreeMap<u32, u32>,
        primary: u32,
        op: PlacementEdit,
    ) -> io::Result<()> {
        use PlacementEdit::*;
        let mut positions = BTreeMap::new();
        let frame = self.scene_frame()?;
        for (&id, &root) in owner {
            if id == root {
                let p = frame
                    .objects
                    .get(&id)
                    .ok_or_else(|| invalid("Missing spatial root"))?
                    .world
                    .origin();
                positions.insert(id, [p.x, p.z]);
            }
        }
        let mut moves = BTreeMap::new();
        let k = self.scene_units().2;
        if matches!(op, DistributeX | DistributeZ) {
            let axis = usize::from(op == DistributeZ);
            let mut order: Vec<_> = positions.iter().map(|(&id, p)| (p[axis], id)).collect();
            if order.len() < 3 {
                return Err(invalid("Distribution needs three independent roots"));
            }
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
            let start = order[0].0;
            let step = (order[order.len() - 1].0 - start) / (order.len() - 1) as f64;
            for (i, (at, id)) in order.into_iter().enumerate() {
                let mut d = [0.; 3];
                d[axis * 2] = start + i as f64 * step - at;
                moves.insert(id, d);
            }
        } else {
            let [cx, cz] = positions[&primary];
            for (id, [x, z]) in positions {
                let [dx, dz] = [x - cx, z - cz];
                let [u, v] = match op {
                    AlignX => [-dx, 0.],
                    AlignZ => [0., -dz],
                    QuarterTurn { clockwise: true } => [-dz - dx, dx - dz],
                    QuarterTurn { clockwise: false } => [dz - dx, -dx - dz],
                    ScaleSpacing(s @ 1..=1000) => [dx, dz].map(|n| n * (f64::from(s) / 100. - 1.)),
                    Snap(s @ 1..) => [x, z].map(|n| {
                        let step = f64::from(s) / k;
                        (n / step).round() * step - n
                    }),
                    Translate(d) => d.map(|n| n as f64 / k),
                    _ => return Err(invalid("Invalid spatial arrangement")),
                };
                moves.insert(id, [u, 0., v]);
            }
        }
        self.move_spatial(owner, moves)
    }

    pub fn arrange(&mut self, selected: &[u32], active: u32, op: PlacementEdit) -> io::Result<()> {
        use PlacementEdit::*;
        self.validate()?;
        let owner = self.selected_roots(selected)?;
        if !selected.contains(&active) {
            return Err(invalid("active object is outside selection"));
        }
        let primary = owner[&active];
        let roots: BTreeMap<_, _> = self
            .objects
            .iter()
            .filter(|p| owner.get(&p.id) == Some(&p.id))
            .map(|p| (p.id, p.at.map(i64::from)))
            .collect();
        if !matches!(op, ParentToActive | Unparent)
            && roots.keys().all(|&id| {
                self.scene
                    .components(id)
                    .is_some_and(|d| d.contains_key(crate::scene::TRANSFORM))
            })
        {
            return self.arrange_spatial(&owner, primary, op);
        }
        let pivot = roots[&primary];
        let mut next = self.clone();
        if matches!(op, ParentToActive | Unparent) {
            if op == ParentToActive && (roots.len() < 2 || primary != active) {
                return Err(invalid("select an independent active parent"));
            }
            for &id in roots.keys() {
                if op == Unparent {
                    next.reparent(id, None)?;
                } else if id != primary {
                    next.reparent(id, Some(primary))?;
                }
            }
        } else {
            let mut delta = BTreeMap::new();
            match op {
                DistributeX | DistributeZ => {
                    let axis = usize::from(op == DistributeZ);
                    let mut order = roots
                        .iter()
                        .map(|(&id, at)| (at[axis], id))
                        .collect::<Vec<_>>();
                    if order.len() < 3 {
                        return Err(invalid("distribution needs three independent roots"));
                    }
                    order.sort_unstable();
                    let gaps = order.len() as i64 - 1;
                    let first = order[0].0;
                    let width = order[order.len() - 1].0 - first;
                    for (i, (p, id)) in order.into_iter().enumerate() {
                        let mut d = [0, 0];
                        d[axis] = first + (width * i as i64 + gaps / 2) / gaps - p;
                        delta.insert(id, d);
                    }
                }
                _ => {
                    for (&id, &[x, z]) in &roots {
                        let [dx, dz] = [x - pivot[0], z - pivot[1]];
                        let d = match op {
                            AlignX => [-dx, 0],
                            AlignZ => [0, -dz],
                            QuarterTurn { clockwise: true } => [-dz - dx, dx - dz],
                            QuarterTurn { clockwise: false } => [dz - dx, -dx - dz],
                            ScaleSpacing(k @ 1..=1000) => {
                                [dx, dz].map(|n| (n * i64::from(k) + n.signum() * 50) / 100 - n)
                            }
                            Snap(step) if step > 0 => [x, z].map(|n| {
                                let unit = i64::from(step);
                                ((n + unit / 2) / unit) * unit - n
                            }),
                            Translate(d) => d,
                            _ => return Err(invalid("invalid placement operation")),
                        };
                        delta.insert(id, d);
                    }
                }
            }
            if self.scene.has_spatial_objects() {
                let mut groups = BTreeMap::<_, BTreeSet<_>>::new();
                for (&id, root) in &owner {
                    groups.entry(delta[root]).or_default().insert(id);
                }
                for (shift, keys) in groups {
                    if shift == [0, 0] {
                        continue;
                    }
                    for (id, data) in self.spatial_moves(&keys, shift)? {
                        next.scene.assign(id, data);
                    }
                }
            }
            for p in &mut next.objects {
                if let Some(root) = owner.get(&p.id) {
                    p.at = absolute(p.at, delta[root])?;
                }
            }
            for group in &mut next.scene.instances {
                let shift = |id: &u32| owner.get(id).map(|key| delta[key]);
                if let Some(d) = group.members.first().and_then(shift)
                    && group.members.iter().all(|id| shift(id) == Some(d))
                {
                    group.translation = group.shifted(d, self.scene_units().2)?;
                    group.origin = absolute(group.origin, d)?;
                }
            }
        }
        next.sync_anchors()?;
        next.validate()?;
        *self = next;
        Ok(())
    }
}
