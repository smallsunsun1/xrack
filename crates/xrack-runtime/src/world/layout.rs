use super::*;
use WorldStatus::*;

fn unique<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    names
        .into_iter()
        .all(|id| !id.is_empty() && seen.insert(id))
}

pub(super) fn valid_scale(v: Vector3D) -> bool {
    [v.x, v.y, v.z].iter().all(|x| (0.01..=100.).contains(x))
}
fn finite(v: Vector3D) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}
fn bounded(v: Vector3D) -> bool {
    [v.x, v.y, v.z].iter().all(|x| x.abs() <= 1e6)
}
pub(super) fn valid_pose(p: GameSpawnPose) -> bool {
    p.center.x.0.is_finite() && p.center.y.0.is_finite() && finite(vector(p.position))
}
fn valid_velocity(b: &WorldRigidBody, v: Vector3D, w: Vector3D) -> bool {
    bounded(v)
        && bounded(w)
        && (b.mode != WorldBodyMode::Planar || (v.z == 0. && w.x == 0. && w.y == 0.))
        && (!b.lock_rotation || w == Vector3D::default())
}
fn valid_shape(s: &WorldShape) -> bool {
    let (x, y) = (s.map_size.x.0, s.map_size.y.0);
    let v = s.size;
    [x, y, v.x, v.y, v.z].iter().all(|&n| n > 0. && n <= 1e6)
        && bounded(s.offset)
        && s.map_offset.x.0.abs() <= 1e6
        && s.map_offset.y.0.abs() <= 1e6
        && match s.kind {
            WorldShapeKind::Box => true,
            WorldShapeKind::Sphere => x == y && v.x == v.y && v.x == v.z,
            WorldShapeKind::Capsule => x <= y && v.x <= v.y && v.x == v.z,
        }
}
fn valid_joint(j: &WorldJoint) -> bool {
    !j.id.trim().is_empty()
        && j.first != j.second
        && bounded(vector(j.first_anchor))
        && bounded(vector(j.second_anchor))
        && bounded(j.first_rotation)
        && bounded(j.second_rotation)
        && j.min >= -1e6
        && j.min <= j.max
        && j.max <= 1e6
        && match j.kind {
            WorldJointKind::Fixed | WorldJointKind::Spherical => j.min == 0. && j.max == 0.,
            WorldJointKind::Prismatic => true,
            WorldJointKind::Revolute => j.min >= -180. && j.max <= 180.,
            WorldJointKind::Distance => j.min >= 0. && j.max > 0.,
        }
}

/// Iterative parent-first traversal. Forward edges are valid. Cycles and
/// references outside the local placement fail before anything is mounted.
pub(super) fn order(parents: &[i64]) -> Option<Vec<usize>> {
    let mut mark = vec![0; parents.len()];
    let mut result = Vec::with_capacity(parents.len());
    let mut path = Vec::new();
    for start in 0..parents.len() {
        let mut i = start as i64;
        while i != -1 {
            let n = usize::try_from(i).ok()?;
            match mark.get(n)? {
                1 => return None,
                2 => break,
                _ => {}
            }
            mark[n] = 1;
            path.push(n);
            i = parents[n];
        }
        while let Some(n) = path.pop() {
            mark[n] = 2;
            result.push(n);
        }
    }
    Some(result)
}

impl GameSpawnPose {
    pub fn compose(self, offset: Self) -> Self {
        Self {
            center: shift(self.center, Vector2D::new(offset.center.x, offset.center.y)),
            position: add(
                self.position,
                self.orientation.rotate(vector(offset.position)),
            ),
            orientation: offset.orientation.then(self.orientation),
        }
    }
    pub fn relative(self, world: Self) -> Self {
        let inv = self.orientation.inverse();
        Self {
            center: Point2D::new(
                Length(world.center.x.0 - self.center.x.0),
                Length(world.center.y.0 - self.center.y.0),
            ),
            position: point(inv.rotate(delta(self.position, world.position))),
            orientation: world.orientation.then(inv),
        }
    }
}

impl WorldConfig {
    pub fn has_room(&self, id: &str) -> bool {
        !id.is_empty() && self.rooms.iter().filter(|r| *r == id).count() == 1
    }

    pub(super) fn layout(&self, spawned: &[WorldPlacement]) -> Checked<Vec<WorldItem>> {
        if self.world_id.is_empty()
            || self.rooms.is_empty()
            || !unique(self.rooms.iter().map(String::as_str))
        {
            return Err(InvalidRoom);
        }
        let mut prefabs = HashMap::new();
        for p in &self.prefabs {
            if p.id.is_empty()
                || p.parts.is_empty()
                || !unique(p.parts.iter().map(|r| r.id.as_str()))
            {
                return Err(InvalidPrefab);
            }
            let keys: HashMap<_, _> = p
                .parts
                .iter()
                .enumerate()
                .map(|(i, x)| (&x.id, i as i64))
                .collect();
            let mut parents = Vec::new();
            for (i, r) in p.parts.iter().enumerate() {
                if r.kind.is_empty() || (i == 0) != r.parent.is_empty() {
                    return Err(InvalidPrefab);
                }
                if !valid_pose(r.offset) {
                    return Err(InvalidPose);
                }
                parents.push(if i == 0 {
                    -1
                } else {
                    *keys.get(&r.parent).ok_or(InvalidPrefab)?
                });
            }
            if order(&parents).is_none() || prefabs.insert(&p.id, (p, parents)).is_some() {
                return Err(InvalidPrefab);
            }
        }
        let mut transforms = HashMap::new();
        for tr in &self.transforms {
            if !self.placements.iter().any(|p| p.id == tr.id)
                || transforms.insert(&tr.id, tr).is_some()
            {
                return Err(InvalidPlacement);
            }
            if !finite(tr.rotation) || !valid_scale(tr.scale) {
                return Err(InvalidPose);
            }
        }
        let mut ids = HashSet::new();
        let mut items = vec![];
        for row in self.placements.iter().chain(spawned) {
            if row.id.is_empty()
                || !ids.insert(&row.id)
                || !self.valid_room(row.lifetime, &row.room)
            {
                return Err(InvalidPlacement);
            }
            let (prefab, parents) = prefabs.get(&row.prefab).ok_or(InvalidPlacement)?;
            let anchor = items.len() as i64;
            for (part, &parent) in prefab.parts.iter().zip(parents) {
                let pose = if parent < 0 {
                    row.pose.compose(part.offset)
                } else {
                    part.offset
                };
                let tr = transforms.get(&row.id).filter(|_| parent < 0);
                items.push(WorldItem {
                    id: row.id.clone(),
                    prefab: row.prefab.clone(),
                    part: part.id.clone(),
                    kind: part.kind.clone(),
                    parent: if parent < 0 { -1 } else { anchor + parent },
                    anchor,
                    lifetime: row.lifetime,
                    room: row.room.clone(),
                    removed: false,
                    value: part.value,
                    data: vec![],
                    pose,
                    rotation: tr.map_or_default(|v| v.rotation),
                    scale: tr.map_or(ONE, |v| v.scale),
                });
            }
        }
        self.validate_physics(&items)?;
        Ok(items)
    }

    fn valid_room(&self, life: WorldLifetime, room: &str) -> bool {
        if life == WorldLifetime::World {
            room.is_empty()
        } else {
            self.has_room(room)
        }
    }
    fn validate_physics(&self, items: &[WorldItem]) -> Checked<()> {
        let mut bodies = HashMap::new();
        if !self.rigid_bodies.is_empty()
            && (!bounded(self.gravity) || !(0.0..=1e6).contains(&self.contact_prediction))
        {
            return Err(InvalidBody);
        }
        for b in &self.rigid_bodies {
            if !((0.0001..=1e6).contains(&b.mass)
                && b.gravity_scale.abs() <= 1e6
                && (0.0..=1e6).contains(&b.friction)
                && (0.0..=1.).contains(&b.restitution)
                && valid_velocity(b, b.velocity, b.angular_velocity))
                || bodies.insert(&b.id, b).is_some()
            {
                return Err(InvalidBody);
            }
        }
        let mut used = HashSet::new();
        let mut rigid = 0;
        for c in &self.colliders {
            let item = items
                .iter()
                .find(|row| row.id == c.id && row.part == c.part)
                .ok_or(InvalidCollider)?;
            if !self.placements.iter().any(|p| p.id == c.id)
                || !used.insert((&c.id, &c.part))
                || u32::try_from(c.layer).is_err()
                || u32::try_from(c.mask).is_err()
                || c.shapes.is_empty()
                || !c.shapes.iter().all(valid_shape)
            {
                return Err(InvalidCollider);
            }
            if item.parent < 0 && !c.sensor && bodies.contains_key(&c.id) {
                rigid += 1;
            }
        }
        if rigid != bodies.len() {
            return Err(InvalidBody);
        }
        if !unique(self.joints.iter().map(|j| j.id.as_str()))
            || !unique(self.motors.iter().map(|m| m.id.as_str()))
        {
            return Err(InvalidJoint);
        }
        for j in &self.joints {
            let a = bodies.get(&j.first).ok_or(InvalidJoint)?;
            let b = bodies.get(&j.second).ok_or(InvalidJoint)?;
            if !valid_joint(j) || (a.mode == WorldBodyMode::Fixed && b.mode == WorldBodyMode::Fixed)
            {
                return Err(InvalidJoint);
            }
        }
        for m in &self.motors {
            let j = self
                .joints
                .iter()
                .find(|j| j.id == m.id)
                .ok_or(InvalidJoint)?;
            if !matches!(j.kind, WorldJointKind::Prismatic | WorldJointKind::Revolute)
                || !(j.min..=j.max).contains(&m.target)
                || !(m.stiffness > 0.
                    && m.stiffness <= 1e6
                    && m.max_force > 0.
                    && m.max_force <= 1e6
                    && (0.0..=1e6).contains(&m.damping))
            {
                return Err(InvalidJoint);
            }
        }
        Ok(())
    }
    pub(super) fn validate_save(&self, s: &WorldSnapshot) -> Checked<Vec<WorldItem>> {
        if s.world != self.world_id
            || !self.has_room(&s.room)
            || !unique(s.motions.iter().map(|m| m.id.as_str()))
            || !unique(s.targets.iter().map(|m| m.id.as_str()))
        {
            return Err(InvalidSnapshot);
        }
        let defaults = self.layout(&s.spawned).map_err(|_| InvalidSnapshot)?;
        let active = |name: &str| {
            s.items
                .iter()
                .any(|item| item.id == name && item.active(&s.room))
        };
        for m in &s.motions {
            let b = self
                .rigid_bodies
                .iter()
                .find(|b| b.id == m.id)
                .ok_or(InvalidSnapshot)?;
            if !active(&m.id)
                || b.mode == WorldBodyMode::Fixed
                || !valid_velocity(b, m.velocity, m.angular_velocity)
            {
                return Err(InvalidSnapshot);
            }
        }
        for t in &s.targets {
            let j = self
                .joints
                .iter()
                .find(|j| j.id == t.id)
                .ok_or(InvalidSnapshot)?;
            if !self.motors.iter().any(|m| m.id == t.id)
                || !(j.min..=j.max).contains(&t.target)
                || !active(&j.first)
                || !active(&j.second)
            {
                return Err(InvalidSnapshot);
            }
        }
        Ok(defaults)
    }
}

impl WorldItem {
    pub(super) fn active(&self, room: &str) -> bool {
        !self.removed && (self.lifetime == WorldLifetime::World || self.room == room)
    }
    pub fn map_transform(&self) -> Transform2D {
        Transform2D::scale(self.scale.x, self.scale.y).then(Transform2D::rotation(-self.rotation.z))
    }
}
impl WorldFrame {
    pub(super) fn resolve(&mut self, config: &WorldConfig) -> Checked<()> {
        let items = &self.snapshot.items;
        if items.len() != self.defaults.len() {
            return Err(InvalidSnapshot);
        }
        self.raw.clear();
        for (p, base) in items.iter().zip(&self.defaults) {
            if p.id != base.id
                || p.prefab != base.prefab
                || p.kind != base.kind
                || p.part != base.part
                || p.anchor != base.anchor
                || (p.parent == -1) != (base.parent == -1)
                || p.parent < -1
                || !config.valid_room(p.lifetime, &p.room)
                || (p.lifetime == WorldLifetime::Visit) != (base.lifetime == WorldLifetime::Visit)
                || (p.lifetime == WorldLifetime::Visit && p.room != base.room)
            {
                return Err(InvalidSnapshot);
            }
            if !valid_pose(p.pose) || !finite(p.rotation) || !valid_scale(p.scale) {
                return Err(InvalidPose);
            }
            if p.parent >= 0 {
                let parent = items.get(p.parent as usize).ok_or(InvalidSnapshot)?;
                if p.anchor != parent.anchor
                    || p.id != parent.id
                    || p.removed != parent.removed
                    || p.lifetime != parent.lifetime
                    || p.room != parent.room
                    || p.rotation != Vector3D::default()
                    || p.scale != ONE
                {
                    return Err(InvalidSnapshot);
                }
            }
            self.raw.push(p.pose);
        }
        let order =
            order(&items.iter().map(|p| p.parent).collect::<Vec<_>>()).ok_or(InvalidSnapshot)?;
        for i in order {
            if let Ok(parent) = usize::try_from(items[i].parent) {
                let pose = self.raw[parent].compose(self.raw[i]);
                if !valid_pose(pose) {
                    return Err(InvalidPose);
                }
                self.raw[i] = pose;
            }
        }
        Ok(())
    }
    pub(super) fn matrix(&self, i: usize) -> Option<Transform3D> {
        let a = self
            .snapshot
            .items
            .get(self.snapshot.items.get(i)?.anchor as usize)?;
        let p = self.raw.get(i)?;
        Some(
            Transform3D::from_trs(
                point(delta(a.pose.position, p.position)),
                p.orientation,
                ONE,
            )
            .then(Transform3D::from_trs(
                a.pose.position,
                Quaternion3D::from_euler(a.rotation),
                a.scale,
            )),
        )
    }
    pub(super) fn refresh_slots(&mut self) -> Checked<()> {
        for e in &self.entities {
            let i = e.index as usize;
            let item = self.snapshot.items.get(i).ok_or(InvalidSnapshot)?;
            let root = self
                .snapshot
                .items
                .get(item.anchor as usize)
                .ok_or(InvalidSnapshot)?;
            let pose = self.raw[i];
            let center = root
                .map_transform()
                .around(root.pose.center)
                .map_point(pose.center);
            let position = self
                .matrix(i)
                .ok_or(InvalidPose)?
                .map_point(Point3D::default());
            let orientation = pose
                .orientation
                .then(Quaternion3D::from_euler(root.rotation));
            if !valid_pose(GameSpawnPose {
                center,
                position,
                orientation,
            }) {
                return Err(InvalidPose);
            }
            let slot = self
                .slots
                .get_mut(e.handle.slot as usize)
                .ok_or(InvalidSnapshot)?;
            *slot = GameSpawnSlot {
                slot: e.handle.slot,
                ticket: e.handle.ticket,
                kind: e.kind.clone(),
                active: true,
                deadline: 0,
                center,
                position,
                orientation,
            };
        }
        Ok(())
    }

    // Resolve relative offsets in the nearest shared ancestor's frame, so
    // very large world coordinates never erase a small local displacement.
    pub fn relative_pose(
        &self,
        child: GameSpawnHandle,
        owner: GameSpawnHandle,
    ) -> Option<GameSpawnPose> {
        let chain = |h| {
            let mut i = self.index(h)?;
            let mut path = vec![];
            for _ in 0..self.snapshot.items.len() {
                let p = self.snapshot.items.get(i)?;
                path.push(i);
                if p.parent < 0 {
                    return Some(path);
                }
                i = p.parent as usize;
            }
            None
        };
        let (mut a, mut b) = (chain(child)?, chain(owner)?);
        while !a.is_empty() && a.last() == b.last() {
            a.pop();
            b.pop();
        }
        let pose = |indices: Vec<usize>| {
            indices
                .into_iter()
                .rev()
                .fold(GameSpawnPose::default(), |v, i| {
                    v.compose(self.snapshot.items[i].pose)
                })
        };
        Some(pose(b).relative(pose(a)))
    }
    pub fn can_reparent(&self, child: GameSpawnHandle, owner: GameSpawnHandle) -> bool {
        let (Some(i), Some(mut j)) = (self.index(child), self.index(owner)) else {
            return false;
        };
        let rows = &self.snapshot.items;
        let p = &rows[i];
        if p.parent < 0 || p.parent as usize == j || p.anchor != rows[j].anchor {
            return false;
        }
        for _ in 0..rows.len() {
            if j == i {
                return false;
            }
            let Some(row) = rows.get(j) else {
                return false;
            };
            if row.parent < 0 {
                return true;
            }
            j = row.parent as usize;
        }
        false
    }
}
