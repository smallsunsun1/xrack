use super::*;
use WorldOp::*;
use WorldStatus::*;

impl WorldFrame {
    pub fn index(&self, h: GameSpawnHandle) -> Option<usize> {
        if h.ticket <= 0 || h.slot < 0 {
            return None;
        }
        self.entities
            .iter()
            .find(|e| e.handle == h)
            .and_then(|e| usize::try_from(e.index).ok())
            .filter(|&i| i < self.snapshot.items.len())
    }
    pub fn handle_at(&self, index: usize) -> GameSpawnHandle {
        self.handles
            .get(index)
            .copied()
            .unwrap_or(GameSpawnHandle::INVALID)
    }
    pub fn edit_of(&self, handle: GameSpawnHandle) -> Option<WorldEdit> {
        let i = self.snapshot.items.get(self.index(handle)?)?.anchor;
        let root = self.snapshot.items.get(i as usize)?;
        Some(WorldEdit {
            index: i,
            ticket: self.handle_at(i as usize).ticket,
            center: root.pose.center,
            position: root.pose.position,
            rotation: root.rotation,
            scale: root.scale,
        })
    }

    pub(super) fn apply(&mut self, config: &WorldConfig, sim: &PhysicsWorld3D, cmd: WorldRequest) {
        self.ok = false;
        self.result = GameSpawnHandle::INVALID;
        self.events = WorldEvents::default();
        let kind = cmd.op;
        // Attribute-only commands have one fallible step: resolving a live
        // item. They do not alter the hierarchy, the simulation or row IDs.
        // Validate before writing so the old value survives a failed command.
        let result = if matches!(kind, SetValue | SetData) {
            self.edit_attribute(cmd)
        } else {
            // All other edits may need the old frame during reconciliation.
            let mut next = self.clone();
            next.transition(config, sim, self, cmd)
                .map(|()| *self = next)
        };
        match result {
            Ok(()) => {
                if kind != Advance {
                    self.revision = self.revision.checked_add(1).unwrap_or(1);
                }
                self.ok = true;
                self.status = Ready;
            }
            Err(status) => {
                if kind == Finish {
                    self.rollback(sim);
                    self.pending.clear();
                }
                self.status = status;
            }
        }
    }

    fn edit_attribute(&mut self, cmd: WorldRequest) -> Checked<()> {
        if self.snapshot.room.is_empty() {
            return Err(InvalidRoom);
        }
        let i = self.index(cmd.handle).ok_or(InvalidPlacement)?;
        let item = &mut self.snapshot.items[i];
        if cmd.op == SetValue {
            item.value = cmd.value;
        } else {
            item.data = cmd.data;
        }
        Ok(())
    }

    fn transition(
        &mut self,
        c: &WorldConfig,
        sim: &PhysicsWorld3D,
        old: &Self,
        cmd: WorldRequest,
    ) -> Checked<()> {
        if self.snapshot.room.is_empty() && !matches!(cmd.op, Start | Restore) {
            return Err(InvalidRoom);
        }
        let active = || old.index(cmd.handle).ok_or(InvalidPlacement);
        let mut mount = false;
        match cmd.op {
            Start => {
                self.defaults = c.layout(&[])?;
                if !c.has_room(&cmd.name) {
                    return Err(InvalidRoom);
                }
                self.snapshot = WorldSnapshot {
                    world: c.world_id.clone(),
                    room: cmd.name,
                    items: self.defaults.clone(),
                    ..Default::default()
                };
                mount = true;
            }
            Restore => {
                self.defaults = c.validate_save(&cmd.saved)?;
                self.snapshot = cmd.saved;
                mount = true;
            }
            Enter => {
                if cmd.name == self.snapshot.room || !c.has_room(&cmd.name) {
                    return Err(InvalidRoom);
                }
                self.snapshot.room = cmd.name;
                for (item, base) in self.snapshot.items.iter_mut().zip(&self.defaults) {
                    if item.lifetime == WorldLifetime::Visit {
                        *item = base.clone();
                    }
                }
                mount = true;
            }
            Instantiate => {
                if cmd.placement.lifetime != WorldLifetime::World
                    && cmd.placement.room != self.snapshot.room
                {
                    return Err(InvalidPlacement);
                }
                let first = self.snapshot.items.len();
                self.snapshot.spawned.push(cmd.placement);
                self.defaults = c.layout(&self.snapshot.spawned)?;
                let additions = self.defaults.get(first..).ok_or(InvalidPlacement)?;
                if additions.is_empty() {
                    return Err(InvalidPlacement);
                }
                self.snapshot.items.extend_from_slice(additions);
                mount = true;
            }
            Respawn => {
                let i = self
                    .snapshot
                    .items
                    .iter()
                    .position(|p| p.id == cmd.name)
                    .ok_or(InvalidPlacement)?;
                if !self.snapshot.items[i].removed
                    || !self
                        .defaults
                        .get(i)
                        .is_some_and(|p| p.active(&self.snapshot.room))
                {
                    return Err(InvalidPlacement);
                }
                for (p, d) in self.snapshot.items.iter_mut().zip(&self.defaults) {
                    if p.id == cmd.name {
                        *p = d.clone();
                    }
                }
                mount = true;
            }
            Remove | Carry | Park => {
                let p = &old.snapshot.items[active()?];
                let carry = cmd.op == Carry;
                if cmd.op != Remove
                    && (p.lifetime == WorldLifetime::Visit
                        || carry == (p.lifetime == WorldLifetime::World))
                {
                    return Err(InvalidPlacement);
                }
                for row in self.snapshot.items.iter_mut().filter(|row| row.id == p.id) {
                    if cmd.op == Remove {
                        row.removed = true;
                    } else {
                        row.lifetime = if carry {
                            WorldLifetime::World
                        } else {
                            WorldLifetime::Room
                        };
                        row.room = if carry {
                            String::new()
                        } else {
                            self.snapshot.room.clone()
                        };
                    }
                }
                if cmd.op != Remove {
                    return Ok(());
                }
                mount = true;
            }
            Move => self.snapshot.items[active()?].pose = cmd.pose,
            Transform => {
                let i = self.snapshot.items[active()?].anchor as usize;
                let anchor = self.snapshot.items.get_mut(i).ok_or(InvalidPlacement)?;
                anchor.rotation = cmd.vector;
                anchor.scale = cmd.scale;
            }
            Reparent => {
                if !self.can_reparent(cmd.handle, cmd.owner) {
                    return Err(InvalidPlacement);
                }
                let index = active()?;
                if cmd.keep {
                    self.snapshot.items[index].pose = self
                        .relative_pose(cmd.handle, cmd.owner)
                        .ok_or(InvalidPose)?;
                }
                self.snapshot.items[index].parent =
                    self.index(cmd.owner).ok_or(InvalidPlacement)? as i64;
            }
            Advance => return self.advance(c, sim),
            Drive | Impulse => return self.control(c, sim, &cmd),
            Edit | Finish => {
                if cmd.edits.is_empty() || cmd.edits.len() > self.entities.len() {
                    return Err(InvalidPose);
                }
                if cmd.op == Finish
                    && (cmd.edits.len() != old.pending.len()
                        || !cmd.edits.iter().zip(&old.pending).all(|(a, b)| {
                            WorldEdit {
                                center: b.center,
                                ..a.clone()
                            } == *b
                        }))
                {
                    return Err(InvalidPose);
                }
                let mut seen = HashSet::new();
                for edit in cmd.edits {
                    let index = edit.index as usize;
                    if edit.ticket <= 0
                        || self.handle_at(index).ticket != edit.ticket
                        || !seen.insert(index)
                    {
                        return Err(InvalidPose);
                    }
                    let item = self.snapshot.items.get_mut(index).ok_or(InvalidPose)?;
                    if item.parent >= 0 {
                        return Err(InvalidPose);
                    }
                    item.rotation = edit.rotation;
                    item.scale = edit.scale;
                    item.pose.position = edit.position;
                    item.pose.center = edit.center;
                }
                self.pending.clear();
            }
            SetValue | SetData | CanReparent | Relative => return Err(InvalidPlacement),
        }
        self.resolve(c).map_err(|e| {
            if cmd.op == Restore {
                InvalidSnapshot
            } else {
                e
            }
        })?;
        if mount {
            self.reconcile(c, old, cmd.op)?;
        }
        // Keeping the world frame edits only the parent edge and local offset.
        // Validate the reconstructed hierarchy above, but preserve the exact
        // mounted poses (including descendants) across the change of basis.
        if cmd.op == Reparent && cmd.keep {
            self.raw.clone_from(&old.raw);
        }
        self.refresh_slots()?;
        self.sync(c, old, sim, cmd.op)
    }

    fn reconcile(&mut self, c: &WorldConfig, old: &Self, op: WorldOp) -> Checked<()> {
        let transition = matches!(op, Start | Restore | Enter);
        let retain = |entity: &WorldEntity| {
            let Some(p) = self.snapshot.items.get(entity.index as usize) else {
                return false;
            };
            match op {
                Start | Restore => false,
                Enter => p.lifetime == WorldLifetime::World,
                _ => !p.removed,
            }
        };
        self.events.exited = old
            .entities
            .iter()
            .rev()
            .filter(|e| !retain(e))
            .cloned()
            .collect();
        self.entities.retain(retain);
        self.handles = vec![GameSpawnHandle::INVALID; self.snapshot.items.len()];
        for e in &self.entities {
            self.handles[e.index as usize] = e.handle;
        }
        let mut vacant = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.active)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        vacant.reverse();
        for (index, p) in self.snapshot.items.iter().enumerate() {
            if self.handles[index].ticket > 0 || !p.active(&self.snapshot.room) {
                continue;
            }
            let slot = vacant.pop().unwrap_or(self.slots.len());
            if slot >= 2048 {
                return Err(Capacity);
            }
            if slot == self.slots.len() {
                self.slots.push(GameSpawnSlot::default());
            }
            self.ticket = self.ticket.checked_add(1).ok_or(Capacity)?;
            let handle = GameSpawnHandle {
                slot: slot as i64,
                ticket: self.ticket,
            };
            let row = WorldEntity {
                id: p.id.clone(),
                part: p.part.clone(),
                kind: p.kind.clone(),
                index: index as i64,
                handle,
            };
            self.handles[index] = handle;
            if self.result.ticket == 0 {
                self.result = handle;
            }
            self.events.entered.push(row.clone());
            self.entities.push(row);
        }
        if op != Remove && self.entities.len() as i64 > c.capacity {
            return Err(Capacity);
        }
        for e in &self.events.exited {
            let slot = self
                .slots
                .get_mut(e.handle.slot as usize)
                .ok_or(InvalidSnapshot)?;
            *slot = GameSpawnSlot {
                slot: e.handle.slot,
                ..Default::default()
            };
        }
        if transition {
            self.visit = self.visit.checked_add(1).ok_or(Capacity)?;
            self.events.changed = true;
        }
        Ok(())
    }
}
