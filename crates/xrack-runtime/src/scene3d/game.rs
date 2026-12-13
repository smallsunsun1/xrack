//! Typed host objects. A prefab supplies the immutable component defaults,
//! each occurrence owns its mutable state and all scene-local leases.
use super::Transform3D;
use crate::{PhysicsWorld3D, SceneScope};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// Process-local, never recycled. Network protocols should assign their own IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId3D(u64);

#[derive(Clone)]
pub struct Prefab3D<T> {
    pub component: T,
    pub local: Transform3D,
    pub children: Vec<Rc<Self>>,
}

impl<T> Prefab3D<T> {
    pub fn new(component: T) -> Self {
        Self {
            component,
            local: Transform3D::IDENTITY,
            children: vec![],
        }
    }
}

pub struct GameObject3D<T> {
    parent: Option<ObjectId3D>,
    prefab: Rc<Prefab3D<T>>,
    local: Option<Transform3D>,
    component: Option<T>,
    pub scope: SceneScope,
}
impl<T> GameObject3D<T> {
    pub fn parent(&self) -> Option<ObjectId3D> {
        self.parent
    }
    pub fn local(&self) -> Transform3D {
        self.local.unwrap_or(self.prefab.local)
    }
    pub fn set_local(&mut self, value: Option<Transform3D>) {
        self.local = value;
    }
    pub fn component(&self) -> &T {
        self.component.as_ref().unwrap_or(&self.prefab.component)
    }
    pub fn edit(&mut self) -> &mut T
    where
        T: Clone,
    {
        self.component
            .get_or_insert_with(|| self.prefab.component.clone())
    }
    pub fn reset_component(&mut self) {
        self.component = None;
    }

    /// Transfer ownership of a live physics body or constraint to this instance.
    pub fn own_body(&mut self, world: &PhysicsWorld3D, body: i64) {
        self.scope.retain(PhysicsLease::Body(world.clone(), body));
    }
    pub fn own_joint(&mut self, world: &PhysicsWorld3D, joint: i64) {
        self.scope.retain(PhysicsLease::Joint(world.clone(), joint));
    }
}

enum PhysicsLease {
    Body(PhysicsWorld3D, i64),
    Joint(PhysicsWorld3D, i64),
}
impl Drop for PhysicsLease {
    fn drop(&mut self) {
        match self {
            Self::Body(w, id) => {
                w.remove(*id);
            }
            Self::Joint(w, id) => {
                w.remove_joint(*id);
            }
        }
    }
}

pub struct GameWorld3D<T> {
    nodes: BTreeMap<ObjectId3D, GameObject3D<T>>,
}
impl<T> Default for GameWorld3D<T> {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::new(),
        }
    }
}
impl<T> GameWorld3D<T> {
    pub fn get(&self, id: ObjectId3D) -> Option<&GameObject3D<T>> {
        self.nodes.get(&id)
    }
    pub fn get_mut(&mut self, id: ObjectId3D) -> Option<&mut GameObject3D<T>> {
        self.nodes.get_mut(&id)
    }
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId3D, &GameObject3D<T>)> {
        self.nodes.iter().map(|(&id, obj)| (id, obj))
    }
    pub fn spawn(&mut self, prefab: Rc<Prefab3D<T>>) -> ObjectId3D {
        self.instantiate(prefab, None)
    }
    fn instantiate(&mut self, prefab: Rc<Prefab3D<T>>, parent: Option<ObjectId3D>) -> ObjectId3D {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = ObjectId3D(NEXT.fetch_add(1, Ordering::Relaxed));
        self.nodes.insert(
            id,
            GameObject3D {
                parent,
                prefab: prefab.clone(),
                local: None,
                component: None,
                scope: SceneScope::new(),
            },
        );
        for child in &prefab.children {
            self.instantiate(child.clone(), Some(id));
        }
        id
    }
    /// Refresh defaults in all matching instances, leaving edits and child topology intact.
    pub fn refresh(&mut self, old: &Rc<Prefab3D<T>>, new: &Rc<Prefab3D<T>>) {
        for obj in self
            .nodes
            .values_mut()
            .filter(|o| Rc::ptr_eq(&o.prefab, old))
        {
            obj.prefab = new.clone();
        }
    }
    pub fn world_transform(&self, id: ObjectId3D) -> Option<Transform3D> {
        let mut current = Some(id);
        let mut world = Transform3D::IDENTITY;
        while let Some(key) = current {
            let n = self.get(key)?;
            world = world.then(n.local());
            current = n.parent;
        }
        Some(world)
    }
    /// Validate before writing, including cycles, stale IDs and singular parents.
    pub fn reparent(
        &mut self,
        id: ObjectId3D,
        parent: Option<ObjectId3D>,
        keep_world: bool,
    ) -> bool {
        let mut current = parent;
        let mut ancestor = Transform3D::IDENTITY;
        while let Some(key) = current {
            if key == id {
                return false;
            }
            let Some(n) = self.get(key) else {
                return false;
            };
            ancestor = ancestor.then(n.local());
            current = n.parent;
        }
        let local = if keep_world {
            let (Some(world), Some(inverse)) = (self.world_transform(id), ancestor.inverse())
            else {
                return false;
            };
            Some(world.then(inverse))
        } else {
            None
        };
        let Some(n) = self.get_mut(id) else {
            return false;
        };
        n.parent = parent;
        if keep_world {
            n.set_local(local);
        }
        true
    }
    pub fn despawn(&mut self, id: ObjectId3D) -> bool {
        if !self.nodes.contains_key(&id) {
            return false;
        }
        let mut queue = vec![id];
        let mut cursor = 0;
        while cursor < queue.len() {
            let p = queue[cursor];
            queue.extend(
                self.iter()
                    .filter_map(|(k, obj)| (obj.parent == Some(p)).then_some(k)),
            );
            cursor += 1;
        }
        for k in queue.into_iter().rev() {
            self.nodes.remove(&k);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::{Point3D, Vector3D};
    fn translate(x: f64) -> Transform3D {
        let mut v = Transform3D::IDENTITY.coefficients();
        v[9] = x;
        Transform3D::from_coefficients(v)
    }
    #[test]
    fn edits_survive_refresh_and_parent_removal_releases_children() {
        let mut graph = GameWorld3D::default();
        let leaf = Rc::new(Prefab3D {
            local: translate(2.),
            ..Prefab3D::new(4)
        });
        let parent = graph.spawn(Rc::new(Prefab3D {
            children: vec![leaf.clone()],
            local: translate(5.),
            ..Prefab3D::new(1)
        }));
        let child = graph
            .iter()
            .find(|(_, o)| o.parent() == Some(parent))
            .unwrap()
            .0;
        let sibling = graph.spawn(leaf.clone());
        assert!(!graph.reparent(parent, Some(child), true));
        assert!(graph.reparent(child, Some(sibling), true));
        assert_eq!(graph.world_transform(child).unwrap().origin().x, 7.);
        let node = graph.get_mut(child).unwrap();
        let token = node.scope.token();
        *node.edit() = 10;
        let w = PhysicsWorld3D::new(Vector3D::default(), 0.05);
        let a = w.add_sphere(Point3D::default(), 1., 1., 0., 0.);
        let p = Point3D::new(3., 0., 0.);
        let b = w.add_box(p, Vector3D::new(1., 1., 1.), 0., 0., 0.);
        let j = w.add_distance_joint(a, b, Point3D::default(), p, 1., 4.);
        assert!(w.joint_active(j));
        node.own_joint(&w, j);
        node.own_body(&w, a);
        graph.refresh(&leaf, &Rc::new(Prefab3D::new(6)));
        assert_eq!(*graph.get(child).unwrap().component(), 10);
        graph.get_mut(child).unwrap().reset_component();
        assert_eq!(*graph.get(child).unwrap().component(), 6);
        graph.despawn(parent);
        assert!(token.is_alive());
        graph.despawn(sibling);
        assert!(!token.is_alive());
        assert!(!w.joint_active(j));
        assert!(!w.remove(a));
        assert!(w.remove(b));
        assert!(!graph.despawn(child));
    }
}
