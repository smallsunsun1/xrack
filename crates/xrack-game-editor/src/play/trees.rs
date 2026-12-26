//! Runtime retirements invalidate editor-only debug state. Keeping a copy
//! is a separate document operation and never changes the live roster.
use super::*;
impl Session {
    pub(super) fn with_roster<T>(
        &mut self,
        perform: impl FnOnce(&mut scene_play::Roster<'_>) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut retired = |id: u32| {
            #[cfg(not(target_arch = "wasm32"))]
            self.actors.monitor.forget(id);
            self.actors.outputs.remove(&id);
            self.transient_marks.remove(&id);
        };
        perform(&mut scene_play::Roster {
            app: &mut self.runtime.app,
            layer: &mut self.layer,
            scene: &mut self.scene,
            modules: &self.profile.native,
            pool: &mut self.pool,
            systems: &mut self.systems,
            pivots: &mut self.pivots,
            scripted: |w, e| w.has::<logic::ActorSource>(e),
            // Pending activation is checkpoint state. Listener presence
            // must not change strict replay between native and scripted hosts.
            ready: true,
            retired: Some(&mut retired),
        })
    }
    pub fn spawned_trees(&self, owner: u32) -> Vec<TreeHandle> {
        scene_play::spawned_trees(&self.runtime.app.world, owner)
    }
    pub fn resolve_tree(&self, h: TreeHandle) -> Option<xrack_ecs::Entity> {
        scene_play::resolve_tree(&self.runtime.app.world, &self.layer, h)
    }
    pub fn spawned_tree(&self, owner: u32) -> Option<u32> {
        self.spawned_trees(owner).first()?.root().id()
    }
    pub fn recycle_tree(&mut self, h: TreeHandle) -> io::Result<u32> {
        self.with_roster(|r| r.recycle_tree(h))
    }
    pub fn recycle_trees(&mut self, handles: &[TreeHandle]) -> io::Result<()> {
        self.with_roster(|r| r.recycle_trees(handles))
    }
    pub fn retire_trees(&mut self, keys: &[u32]) -> io::Result<()> {
        self.with_roster(|r| r.retire_trees(keys))
    }
    pub fn spawn_tree_at(&mut self, prototype: u32, at: [u32; 2]) -> io::Result<u32> {
        self.with_roster(|r| r.spawn_tree_at(prototype, at))
    }
    pub fn spawn_trees_at(
        &mut self,
        prototype: u32,
        positions: &[[u32; 2]],
    ) -> io::Result<Vec<u32>> {
        self.with_roster(|r| r.spawn_trees_at(prototype, positions))
    }
    pub(super) fn flush_tree_commands(&mut self) -> io::Result<()> {
        self.with_roster(|r| r.flush_tree_commands())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn keep_tree(
        &self,
        draft: &WorldMap,
        root: u32,
        prototype: u32,
        at: [u32; 2],
        name: Option<String>,
    ) -> io::Result<(WorldMap, u32)> {
        let mut next = draft.clone();
        let created = next.copy_hierarchy(prototype, at, &self.profile)?;
        let keys = self.scene.subtree_ids(root)?;
        let live = keys
            .iter()
            .filter_map(|&id| self.prototype(id).map(|p| (p, id)))
            .collect::<BTreeMap<_, _>>();
        if keys.len() != created.len() || created.iter().any(|(p, _)| !live.contains_key(p)) {
            return Err(invalid("The prototype hierarchy has changed"));
        }
        let links: BTreeMap<_, _> = created.iter().map(|(p, key)| (live[p], *key)).collect();
        for &(p, key) in &created {
            let entity = self
                .entity(live[&p])
                .ok_or_else(|| invalid("Missing live actor"))?;
            let mut data = self
                .profile
                .capture_checked(&self.runtime.app.world, entity)
                .map_err(io::Error::other)?;
            for (component, fields) in &mut data {
                let rows = self
                    .profile
                    .inspect_fields(component, Some(fields), None)
                    .map_err(io::Error::other)?;
                for (path, prop, text) in rows.iter() {
                    if prop.kind == xrack_ecs::FieldKind::Entity && text != "0" {
                        let id = text.parse::<u32>().map_err(io::Error::other)?;
                        if let Some(target) = links.get(&id) {
                            fields.insert(path.to_owned(), target.to_string());
                        } else if !draft.objects.iter().any(|o| o.id == id) {
                            return Err(invalid("Object still references a runtime-only entity"));
                        }
                    }
                }
            }
            next.set_components(key, data)?;
        }
        next.validate_references(&self.profile)?;
        let key = created[0].1;
        if let Some(name) = name {
            next.capture_hierarchy(name, key, &self.profile)?;
        }
        Ok((next, key))
    }
}
