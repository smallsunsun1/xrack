use super::*;
use PoolOp::*;

/// Each reuse of a slot gets a fresh ticket. The live instance list follows
/// spawn order and is kept separate from the stable, capacity-sized slot table.
#[derive(Default)]
pub struct GameSpawnPool {
    slots: Vec<GameSpawnSlot>,
    instances: Vec<GameSpawnHandle>,
    free: Vec<usize>,
    pending: Vec<bool>,
    parents: Vec<i64>,
    offsets: Vec<GameSpawnPose>,
    tick: i64,
    ticket: i64,
    next_deadline: Option<i64>,
    links: usize,
    queued: usize,
}

impl GameSpawnSnapshot {
    /// Verify the slot partition and resolve even forward parent links iteratively.
    fn resolved(&self, last_ticket: i64) -> Option<Vec<GameSpawnPose>> {
        let n = self.rows.len();
        if n > LIMIT
            || self.tick < 0
            || self.free.len() > n
            || self.queued.len() > n - self.free.len()
            || last_ticket
                .checked_add((n - self.free.len()) as i64)
                .is_none()
        {
            return None;
        }
        let mut seen = vec![false; n];
        for &slot in &self.free {
            let i = usize::try_from(slot).ok()?;
            if !self.rows.get(i)?.kind.is_empty() || std::mem::replace(&mut seen[i], true) {
                return None;
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if row.kind.is_empty() != seen[i]
                || (row.deadline != 0 && (row.kind.is_empty() || row.deadline <= self.tick))
                || !valid_pose(row.pose)
            {
                return None;
            }
        }
        for &slot in &self.queued {
            let occupied = seen.get_mut(usize::try_from(slot).ok()?)?;
            if std::mem::replace(occupied, true) {
                return None;
            }
        }
        let mut poses: Vec<_> = self.rows.iter().map(|row| row.pose).collect();
        if self.parents.is_empty() {
            return Some(poses);
        }
        if self.parents.len() != n || self.parents.iter().all(|&p| p == -1) {
            return None;
        }
        for i in order(&self.parents)? {
            if let Ok(parent) = usize::try_from(self.parents[i]) {
                if self.rows[i].kind.is_empty() || self.rows[parent].kind.is_empty() {
                    return None;
                }
                let pose = poses[parent].compose(poses[i]);
                if !valid_pose(pose) {
                    return None;
                }
                poses[i] = pose;
            }
        }
        Some(poses)
    }
    pub fn is_valid(&self) -> bool {
        self.resolved(0).is_some()
    }
    pub fn valid_selection(&self, slot: i64) -> bool {
        slot == -1
            || self
                .rows
                .get(slot as usize)
                .is_some_and(|row| !row.kind.is_empty())
    }
}

impl GameSpawnPool {
    pub const MAX_CAPACITY: usize = LIMIT;
    pub fn new() -> Self {
        Self::default()
    }
    pub fn tick(&self) -> i64 {
        self.tick
    }
    pub fn slots(&self) -> &[GameSpawnSlot] {
        &self.slots
    }
    pub fn instances(&self) -> &[GameSpawnHandle] {
        &self.instances
    }
    pub fn available(&self) -> usize {
        self.free.len()
    }
    pub fn active_count(&self) -> usize {
        self.instances.len()
    }
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }
    pub fn link_count(&self) -> usize {
        self.links
    }
    pub fn queued_count(&self) -> usize {
        self.queued
    }
    pub fn get(&self, h: GameSpawnHandle) -> Option<&GameSpawnSlot> {
        self.slots
            .get(h.slot as usize)
            .filter(|r| r.active && r.ticket == h.ticket)
    }
    pub fn handle_at(&self, slot: usize) -> Option<GameSpawnHandle> {
        self.slots
            .get(slot)
            .filter(|s| s.active)
            .map(GameSpawnSlot::handle)
    }
    pub fn instance_index(&self, h: GameSpawnHandle) -> Option<usize> {
        self.instances.iter().position(|v| *v == h)
    }
    pub fn is_queued(&self, h: GameSpawnHandle) -> bool {
        self.get(h).is_some() && self.pending[h.slot as usize]
    }
    pub fn parent_of(&self, h: GameSpawnHandle) -> Option<GameSpawnHandle> {
        self.get(h)?;
        self.handle_at(self.parents[h.slot as usize] as usize)
    }
    pub fn local_pose(&self, h: GameSpawnHandle) -> Option<GameSpawnPose> {
        self.get(h)?;
        Some(self.offsets[h.slot as usize])
    }
    pub fn accepts_parent(&self, child: GameSpawnHandle, owner: GameSpawnHandle) -> bool {
        if self.get(child).is_none() || self.get(owner).is_none() {
            return false;
        }
        let mut cursor = owner.slot;
        while cursor >= 0 {
            if cursor == child.slot {
                return false;
            }
            cursor = self.parents[cursor as usize];
        }
        true
    }
    pub fn relative_pose(
        &self,
        child: GameSpawnHandle,
        owner: GameSpawnHandle,
    ) -> Option<GameSpawnPose> {
        let a = self.get(child)?;
        let b = self.get(owner)?;
        let chain = |mut i: i64| {
            let mut path = vec![];
            while i >= 0 {
                path.push(i as usize);
                i = self.parents[i as usize];
            }
            path
        };
        let (mut left, mut right) = (chain(child.slot), chain(owner.slot));
        if left.last() != right.last() {
            return Some(b.pose().relative(a.pose()));
        }
        while !left.is_empty() && left.last() == right.last() {
            left.pop();
            right.pop();
        }
        let project = |path: Vec<usize>| {
            path.into_iter()
                .rev()
                .fold(GameSpawnPose::default(), |p, i| p.compose(self.offsets[i]))
        };
        Some(project(right).relative(project(left)))
    }
    pub fn reserve(&mut self, n: usize) -> bool {
        let current = self.capacity();
        if !(current..=LIMIT).contains(&n) {
            return false;
        }
        self.slots.extend((current..n).map(GameSpawnSlot::vacant));
        self.free.extend((current..n).rev());
        self.pending.resize(n, false);
        self.parents.resize(n, -1);
        self.offsets.resize(n, GameSpawnPose::default());
        true
    }
    pub fn spawn(&mut self, request: GameSpawnRequest) -> Option<GameSpawnHandle> {
        self.spawn_batch(&[request]).pop()
    }
    pub fn spawn_batch(&mut self, requests: &[GameSpawnRequest]) -> Vec<GameSpawnHandle> {
        let n = requests.len();
        if n == 0
            || n > self.available()
            || self.ticket.checked_add(n as i64).is_none()
            || requests.iter().any(|r| {
                r.kind.is_empty()
                    || r.lifetime < 0
                    || self.tick.checked_add(r.lifetime).is_none()
                    || !valid_pose(r.pose)
            })
        {
            return Vec::new();
        }
        let mut result = Vec::with_capacity(n);
        for (r, i) in requests
            .iter()
            .zip(self.free.drain(self.free.len() - n..).rev())
        {
            self.ticket += 1;
            let deadline = if r.lifetime == 0 {
                0
            } else {
                self.tick + r.lifetime
            };
            if deadline != 0 {
                self.next_deadline = Some(self.next_deadline.map_or(deadline, |v| v.min(deadline)));
            }
            let row = &mut self.slots[i];
            row.active = true;
            row.ticket = self.ticket;
            row.kind.clone_from(&r.kind);
            row.deadline = deadline;
            row.with_pose(r.pose);
            self.offsets[i] = r.pose;
            result.push(row.handle());
        }
        self.instances.extend_from_slice(&result);
        result
    }
    fn children(&self) -> Vec<Vec<usize>> {
        let mut result = vec![vec![]; self.capacity()];
        for (i, &p) in self.parents.iter().enumerate() {
            if p >= 0 {
                result[p as usize].push(i);
            }
        }
        result
    }
    /// Calculate all descendants before publishing even the first root.
    fn place(&mut self, mut rows: Vec<(usize, GameSpawnPose)>) -> Option<Vec<usize>> {
        if rows.iter().any(|(_, p)| !valid_pose(*p)) {
            return None;
        }
        if self.links > 0 {
            let children = self.children();
            let mut cursor = 0;
            while cursor < rows.len() {
                let (i, p) = rows[cursor];
                for &j in &children[i] {
                    let next = p.compose(self.offsets[j]);
                    if !valid_pose(next) {
                        return None;
                    }
                    rows.push((j, next));
                }
                cursor += 1;
            }
        }
        Some(
            rows.into_iter()
                .map(|(i, p)| {
                    self.slots[i].with_pose(p);
                    i
                })
                .collect(),
        )
    }
    fn link(&mut self, i: usize, parent: i64, offset: GameSpawnPose) {
        self.links -= usize::from(self.parents[i] >= 0);
        self.parents[i] = parent;
        self.offsets[i] = offset;
        self.links += usize::from(parent >= 0);
    }
    fn edit(
        &mut self,
        kind: PoolOp,
        h: GameSpawnHandle,
        owner: GameSpawnHandle,
        p: GameSpawnPose,
    ) -> Option<Vec<usize>> {
        let current = self.get(h)?.pose();
        let i = h.slot as usize;
        let parent = self.parents[i];
        let (parent, world, local) = match kind {
            Attach | Reparent => {
                if !self.accepts_parent(h, owner) {
                    return None;
                }
                if kind == Reparent {
                    let relative = self.relative_pose(h, owner)?;
                    if !valid_pose(relative) {
                        return None;
                    }
                    self.link(i, owner.slot, relative);
                    return Some(vec![]);
                }
                (owner.slot, self.get(owner)?.pose().compose(p), p)
            }
            Detach => {
                if parent < 0 {
                    return None;
                }
                self.link(i, -1, current);
                return Some(vec![]);
            }
            MoveLocal if parent >= 0 => (parent, self.slots[parent as usize].pose().compose(p), p),
            MoveWorld if parent >= 0 => (parent, p, self.slots[parent as usize].pose().relative(p)),
            MoveWorld | MoveLocal => (-1, p, p),
            _ => return None,
        };
        if !valid_pose(local) {
            return None;
        }
        let rows = self.place(vec![(i, world)])?;
        self.link(i, parent, local);
        Some(rows)
    }
    pub fn attach(
        &mut self,
        child: GameSpawnHandle,
        owner: GameSpawnHandle,
        offset: GameSpawnPose,
    ) -> bool {
        self.edit(Attach, child, owner, offset).is_some()
    }
    pub fn reparent(&mut self, child: GameSpawnHandle, owner: GameSpawnHandle) -> bool {
        self.edit(Reparent, child, owner, Default::default())
            .is_some()
    }
    pub fn detach(&mut self, h: GameSpawnHandle) -> bool {
        self.edit(Detach, h, GameSpawnHandle::INVALID, Default::default())
            .is_some()
    }
    pub fn move_local(&mut self, h: GameSpawnHandle, p: GameSpawnPose) -> bool {
        self.edit(MoveLocal, h, GameSpawnHandle::INVALID, p)
            .is_some()
    }
    pub fn move_to(&mut self, h: GameSpawnHandle, p: GameSpawnPose) -> bool {
        self.edit(MoveWorld, h, GameSpawnHandle::INVALID, p)
            .is_some()
    }
    fn edit_roots(
        &mut self,
        handles: &[GameSpawnHandle],
        poses: &[GameSpawnPose],
    ) -> Option<Vec<usize>> {
        if handles.is_empty() || handles.len() != poses.len() || handles.len() > self.active_count()
        {
            return None;
        }
        let mut seen = HashSet::new();
        let mut seeds = vec![];
        for (&h, &p) in handles.iter().zip(poses) {
            let i = self.get(h)?.slot as usize;
            if self.parents[i] >= 0 || !seen.insert(i) {
                return None;
            }
            seeds.push((i, p));
        }
        let changed = self.place(seeds.clone())?;
        for (i, p) in seeds {
            self.offsets[i] = p;
        }
        Some(changed)
    }
    pub fn move_roots(&mut self, handles: &[GameSpawnHandle], poses: &[GameSpawnPose]) -> bool {
        self.edit_roots(handles, poses).is_some()
    }

    pub fn queue_release(&mut self, h: GameSpawnHandle) -> bool {
        if self.get(h).is_none() || self.is_queued(h) {
            return false;
        }
        self.pending[h.slot as usize] = true;
        self.queued += 1;
        true
    }
    pub fn cancel_release(&mut self, h: GameSpawnHandle) -> bool {
        if !self.is_queued(h) {
            return false;
        }
        self.pending[h.slot as usize] = false;
        self.queued -= 1;
        true
    }
    pub fn queue_subtree(&mut self, h: GameSpawnHandle) -> usize {
        if self.get(h).is_none() {
            return 0;
        }
        let children = self.children();
        let mut nodes = vec![h.slot as usize];
        let before = self.queued;
        while let Some(i) = nodes.pop() {
            self.queue_release(self.slots[i].handle());
            nodes.extend_from_slice(&children[i]);
        }
        self.queued - before
    }

    // Retire in slot order. Remove visual delegates backwards so survivors
    // retain their relative order and row keys. Children become independent.
    fn retire(&mut self, reason: SpawnExitReason, only: Option<GameSpawnHandle>) -> PoolUpdate {
        let mut out = PoolUpdate {
            ok: true,
            reason,
            ..Default::default()
        };
        if self.instances.is_empty() || (reason == SpawnExitReason::Queued && self.queued == 0) {
            return out;
        }
        // A single release already identifies its slot. Keep the ticket
        // check below, and scan all slots only for batched operations.
        let range = match only {
            Some(h) if self.get(h).is_some() => h.slot as usize..h.slot as usize + 1,
            Some(_) => return out,
            None => 0..self.capacity(),
        };
        let mut rescan_deadline = false;
        for i in range {
            let row = &self.slots[i];
            if !row.active
                || !match reason {
                    SpawnExitReason::Released => Some(row.handle()) == only,
                    SpawnExitReason::Expired => row.deadline > 0 && row.deadline <= self.tick,
                    SpawnExitReason::Queued => self.pending[i],
                    SpawnExitReason::Cleared => true,
                }
            {
                continue;
            }
            rescan_deadline |= self.next_deadline == Some(row.deadline);
            if reason == SpawnExitReason::Expired {
                out.expired.push(row.handle());
            }
            self.cancel_release(self.slots[i].handle());
            self.link(i, -1, GameSpawnPose::default());
            out.retired.push(std::mem::replace(
                &mut self.slots[i],
                GameSpawnSlot::vacant(i),
            ));
            out.rows.push(self.slots[i].clone());
            self.free.push(i);
        }
        if self.links > 0 {
            for i in 0..self.capacity() {
                let parent = self.parents[i];
                if parent >= 0 && !self.slots[parent as usize].active {
                    self.link(i, -1, self.slots[i].pose());
                }
            }
        }
        if let Some(h) = only {
            if let Some(i) = self.instance_index(h) {
                out.removed.push(i as i64);
                self.instances.remove(i);
            }
        } else {
            for (i, h) in self.instances.iter().enumerate().rev() {
                if !self.slots[h.slot as usize].active {
                    out.removed.push(i as i64);
                }
            }
            self.instances
                .retain(|h| self.slots[h.slot as usize].active);
        }
        if rescan_deadline {
            self.next_deadline = self
                .instances
                .iter()
                .map(|h| self.slots[h.slot as usize].deadline)
                .filter(|&d| d > 0)
                .min();
        }
        out.count = out.retired.len() as i64;
        out
    }
    pub fn release(&mut self, h: GameSpawnHandle) -> bool {
        self.get(h).is_some() && self.retire(SpawnExitReason::Released, Some(h)).count == 1
    }
    pub fn flush_releases(&mut self) -> usize {
        self.retire(SpawnExitReason::Queued, None).retired.len()
    }
    pub fn clear(&mut self) -> usize {
        self.retire(SpawnExitReason::Cleared, None).retired.len()
    }
    fn age(&mut self, ticks: i64) -> PoolUpdate {
        if ticks > 0 {
            self.tick = self.tick.saturating_add(ticks);
            if self.next_deadline.is_some_and(|d| d <= self.tick) {
                return self.retire(SpawnExitReason::Expired, None);
            }
        }
        PoolUpdate {
            ok: true,
            ..Default::default()
        }
    }
    pub fn advance(&mut self, ticks: i64) -> Vec<GameSpawnHandle> {
        self.age(ticks).expired
    }

    pub fn snapshot(&self) -> GameSpawnSnapshot {
        GameSpawnSnapshot {
            tick: self.tick,
            rows: self
                .slots
                .iter()
                .enumerate()
                .map(|(i, r)| GameSpawnSnapshotRow {
                    kind: r.kind.clone(),
                    deadline: r.deadline,
                    pose: self.offsets[i],
                })
                .collect(),
            free: self.free.iter().map(|&i| i as i64).collect(),
            queued: self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, v)| **v)
                .map(|(i, _)| i as i64)
                .collect(),
            parents: if self.links > 0 {
                self.parents.clone()
            } else {
                vec![]
            },
        }
    }
    pub fn validate_snapshot(&self, s: &GameSpawnSnapshot) -> bool {
        s.resolved(self.ticket).is_some()
    }
    pub fn restore(&mut self, s: &GameSpawnSnapshot) -> bool {
        let Some(poses) = s.resolved(self.ticket) else {
            return false;
        };
        let mut next = Self {
            tick: s.tick,
            ticket: self.ticket,
            ..Default::default()
        };
        next.reserve(poses.len());
        next.free = s.free.iter().map(|&i| i as usize).collect();
        for (i, (saved, world)) in s.rows.iter().zip(poses).enumerate() {
            if saved.kind.is_empty() {
                continue;
            }
            next.ticket += 1;
            let row = &mut next.slots[i];
            row.ticket = next.ticket;
            row.kind.clone_from(&saved.kind);
            row.active = true;
            row.deadline = saved.deadline;
            row.with_pose(world);
            next.instances.push(row.handle());
            next.link(i, s.parents.get(i).copied().unwrap_or(-1), saved.pose);
        }
        for &slot in &s.queued {
            next.pending[slot as usize] = true;
        }
        next.queued = s.queued.len();
        next.next_deadline = next
            .slots
            .iter()
            .filter(|r| r.deadline > 0)
            .map(|r| r.deadline)
            .min();
        *self = next;
        true
    }
}

impl GameSpawnPool {
    /// Generated component adapter. The command is applied once, then the
    /// owner can publish the returned rows before notifying any subscribers.
    pub fn apply(&mut self, request: PoolRequest) -> PoolUpdate {
        let mut out = PoolUpdate {
            ok: true,
            ..Default::default()
        };
        let h = request.handle;
        match request.op {
            Reserve => {
                let before = self.capacity();
                out.ok = self.reserve(request.amount as usize);
                out.rows = self.slots[before..].to_vec();
            }
            Add => {
                out.added = self.spawn_batch(&request.requests);
                out.ok = !out.added.is_empty();
                out.rows = out
                    .added
                    .iter()
                    .filter_map(|h| self.get(*h).cloned())
                    .collect();
            }
            Release if self.get(h).is_some() => {
                out = self.retire(SpawnExitReason::Released, Some(h))
            }
            Flush => out = self.retire(SpawnExitReason::Queued, None),
            Clear => out = self.retire(SpawnExitReason::Cleared, None),
            Advance => out = self.age(request.amount),
            Queue => out.ok = self.queue_release(h),
            Cancel => out.ok = self.cancel_release(h),
            QueueTree => out.count = self.queue_subtree(h) as i64,
            operation @ (MoveRoots | Attach | Detach | MoveLocal | MoveWorld | Reparent) => {
                let changed = if operation == MoveRoots {
                    self.edit_roots(&request.handles, &request.poses)
                } else {
                    self.edit(operation, h, request.owner, request.pose)
                };
                out.ok = changed.is_some();
                if let Some(indices) = changed {
                    out.rows = indices.into_iter().map(|i| self.slots[i].clone()).collect();
                }
            }
            Restore => {
                out.ok = self.restore(&request.snapshot);
                if out.ok {
                    out.rows = self.slots.clone();
                    out.added = self.instances.clone();
                    out.reset = true;
                }
            }
            _ => out.ok = false,
        }
        out.capacity = self.capacity() as i64;
        out.available = self.available() as i64;
        out.queued = self.queued_count() as i64;
        out.links = self.link_count() as i64;
        out.tick = self.tick;
        out
    }

    pub(in crate::world) fn inspect(&self, request: PoolRequest) -> PoolRead {
        let mut result = PoolRead {
            handle: GameSpawnHandle::INVALID,
            ..Default::default()
        };
        let h = request.handle;
        match request.op {
            Snapshot => result.snapshot = self.snapshot(),
            Validate => result.ok = self.validate_snapshot(&request.snapshot),
            Parent => result.handle = self.parent_of(h).unwrap_or(GameSpawnHandle::INVALID),
            Queued => result.ok = self.is_queued(h),
            Local => result.pose = self.local_pose(h).unwrap_or_default(),
            Relative => result.pose = self.relative_pose(h, request.owner).unwrap_or_default(),
            Accepts => result.ok = self.accepts_parent(h, request.owner),
            Compose => result.pose = request.base.compose(request.pose),
            ValidPose => result.ok = valid_pose(request.pose),
            _ => {}
        }
        result
    }
}
