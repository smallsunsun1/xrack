use crate::ItemKind;
use crate::{Component, Node, Property, RowKey};
use std::{
    any::Any,
    cell::{Cell, OnceCell, RefCell},
    collections::VecDeque,
    ops::Deref,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use web_time::Instant;

type BuildStep = Box<dyn FnOnce() -> Result<(), String>>;

#[derive(Default)]
struct BuildSteps {
    children: VecDeque<BuildStep>,
    complete: Vec<BuildStep>,
}

/// Construction jobs owned by one deferred Loader request.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct LoaderBuild(Rc<RefCell<BuildSteps>>);

thread_local! {
    static CURRENT_BUILD: RefCell<Option<LoaderBuild>> = const { RefCell::new(None) };
}

impl LoaderBuild {
    pub fn current() -> Option<Self> {
        CURRENT_BUILD.with(|current| current.borrow().clone())
    }

    pub fn enqueue(&self, step: impl FnOnce() -> Result<(), String> + 'static) {
        self.0.borrow_mut().children.push_back(Box::new(step));
    }

    pub fn complete(&self, step: impl FnOnce() -> Result<(), String> + 'static) {
        self.0.borrow_mut().complete.push(Box::new(step));
    }

    fn scope<R>(&self, run: impl FnOnce() -> R) -> R {
        struct Restore(Option<LoaderBuild>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT_BUILD.with(|current| current.replace(self.0.take()));
            }
        }
        let _restore = Restore(CURRENT_BUILD.with(|current| current.replace(Some(self.clone()))));
        run()
    }

    fn advance(&self, deadline: Option<Instant>, mut remaining: usize) -> Result<bool, String> {
        loop {
            let mut steps = self.0.borrow_mut();
            if steps.children.is_empty() && steps.complete.is_empty() {
                return Ok(true);
            }
            if deadline.is_some_and(|deadline| remaining == 0 || Instant::now() >= deadline) {
                return Ok(false);
            }
            let step = steps.children.pop_front().or_else(|| steps.complete.pop());
            drop(steps);
            if let Some(step) = step {
                self.scope(step)?;
            }
            remaining = remaining.saturating_sub(1);
        }
    }
}

/// Generated child storage. During a Loader build the child is filled by
/// a construction job before the containing component is published.
#[doc(hidden)]
pub struct LoaderChild<T>(ChildStorage<T>);

enum ChildStorage<T> {
    Ready(T),
    Pending(Rc<std::cell::OnceCell<T>>),
}

impl<T: 'static> LoaderChild<T> {
    pub fn new(create: impl FnOnce() -> T + 'static) -> Self {
        let Some(build) = LoaderBuild::current() else {
            return Self(ChildStorage::Ready(create()));
        };
        let value = Rc::new(std::cell::OnceCell::new());
        let target = Rc::downgrade(&value);
        build.enqueue(move || {
            if let Some(target) = target.upgrade() {
                let _ = target.set(create());
            }
            Ok(())
        });
        Self(ChildStorage::Pending(value))
    }
}

impl<T> Deref for LoaderChild<T> {
    type Target = T;

    #[expect(
        clippy::expect_used,
        reason = "a Loader publishes the component after all child jobs finish"
    )]
    fn deref(&self) -> &T {
        match &self.0 {
            ChildStorage::Ready(value) => value,
            ChildStorage::Pending(value) => value.get().expect("component child initialized"),
        }
    }
}

#[derive(Default)]
struct PendingBuild {
    gate: Rc<Property<bool>>,
    build: LoaderBuild,
    started: bool,
}

/// Stores the live candidate and the jobs required to finish a deferred candidate.
#[doc(hidden)]
#[derive(Default)]
pub struct LoaderSlot {
    #[doc(hidden)]
    pub lifecycle: LoaderLifecycle,
    instance: RefCell<Option<(usize, Rc<dyn Any>)>>,
    pending: RefCell<Option<(usize, PendingBuild)>>,
    mounted: Property<Option<usize>>,
    handle: Cell<i64>,
}

impl LoaderSlot {
    pub fn get<T: 'static>(&self, candidate: usize) -> Option<Rc<T>> {
        if self.mounted.cached_value() != Some(Some(candidate)) {
            return None;
        }
        self.storage(candidate)
    }

    fn storage<T: 'static>(&self, candidate: usize) -> Option<Rc<T>> {
        let instance = self.instance.borrow();
        let (current, value) = instance.as_ref()?;
        if *current != candidate {
            return None;
        }
        value.clone().downcast().ok()
    }

    #[doc(hidden)]
    pub fn item<T: 'static>(
        &self,
        candidate: usize,
        component: crate::WeakComponent<T>,
    ) -> Option<LoaderItem<T>> {
        if self.mounted.cached_value() != Some(Some(candidate)) {
            return None;
        }
        let instance = self.instance.borrow();
        let (current, storage) = instance.as_ref()?;
        (*current == candidate).then(|| LoaderItem {
            mount: Rc::downgrade(storage),
            component,
        })
    }

    pub fn is_mounted(&self, candidate: i64) -> bool {
        self.mounted.get(|| None) == usize::try_from(candidate).ok() && candidate >= 0
    }

    /// Return the identity of the selected mount, allocating it only on demand.
    pub fn mounted_handle(&self, candidate: i64) -> i64 {
        if !self.is_mounted(candidate) {
            return 0;
        }
        let id = self.handle.get();
        if id != 0 {
            return id;
        }
        let id = crate::component::dynamic_children::new_component_handle();
        self.handle.set(id);
        id
    }

    pub fn matches_handle(&self, candidate: i64, id: i64) -> bool {
        self.is_mounted(candidate) && id != 0 && self.handle.get() == id
    }

    /// Observe the mount before reading the live child. A changed selection
    /// must never expose the outgoing candidate while it is still in storage.
    pub fn read_mounted<T: 'static>(&self, candidate: usize) -> Option<Rc<T>> {
        (self.mounted.get(|| None) == Some(candidate))
            .then(|| self.storage(candidate))
            .flatten()
    }

    pub fn render<T: Default + 'static>(
        &self,
        candidate: usize,
        deferred: bool,
        prepare: impl FnOnce(&T),
        render: impl FnOnce(&T) -> Node,
    ) -> Node {
        self.try_render(
            candidate,
            deferred,
            |value| Ok(prepare(value)),
            |value| Ok(render(value)),
            |error| panic!("generated component construction failed: {error}"),
        )
        .unwrap_or_else(|error: std::convert::Infallible| match error {})
    }

    pub fn try_render<T: Default + 'static, E>(
        &self,
        candidate: usize,
        deferred: bool,
        prepare: impl FnOnce(&T) -> Result<(), E>,
        render: impl FnOnce(&T) -> Result<Node, E>,
        build_error: impl FnOnce(String) -> E,
    ) -> Result<Node, E> {
        self.try_update(
            candidate,
            (deferred, false),
            prepare,
            render,
            |frame| {
                let mut node = Node::hidden();
                node.set_loader_frame(frame);
                node
            },
            build_error,
        )
    }

    pub fn prepare_scene<T: Default + 'static>(
        &self,
        candidate: usize,
        deferred: bool,
        prepare: impl FnOnce(&T),
        mount: impl FnOnce(&T) -> Option<LoaderMount>,
    ) -> SceneLoaderRegistration {
        self.try_prepare_scene(
            candidate,
            deferred,
            |value| Ok(prepare(value)),
            |value| Ok(mount(value)),
            |error| panic!("generated 3D component construction failed: {error}"),
        )
        .unwrap_or_else(|error: std::convert::Infallible| match error {})
    }

    pub fn try_prepare_scene<T: Default + 'static, E>(
        &self,
        candidate: usize,
        deferred: bool,
        prepare: impl FnOnce(&T) -> Result<(), E>,
        mount: impl FnOnce(&T) -> Result<Option<LoaderMount>, E>,
        build_error: impl FnOnce(String) -> E,
    ) -> Result<SceneLoaderRegistration, E> {
        self.try_update(
            candidate,
            (deferred, true),
            prepare,
            |value| mount(value).map(|mount| SceneLoaderRegistration { frame: None, mount }),
            SceneLoaderRegistration::waiting,
            build_error,
        )
    }

    pub(super) fn try_update<T: Default + 'static, Output, E>(
        &self,
        candidate: usize,
        (deferred, prepare_sync): (bool, bool),
        prepare: impl FnOnce(&T) -> Result<(), E>,
        ready: impl FnOnce(&T) -> Result<Output, E>,
        waiting: impl FnOnce(LoaderFrame) -> Output,
        build_error: impl FnOnce(String) -> E,
    ) -> Result<Output, E> {
        if let Some(value) = self.get::<T>(candidate) {
            return ready(&value);
        }

        let stored = self.storage::<T>(candidate);
        if stored.is_none() {
            self.instance.take();
            self.handle.set(0);
            self.mounted.set_if_changed(None);
        }
        let mut request = self
            .pending
            .take()
            .and_then(|(key, build)| (key == candidate).then_some(build));
        if deferred {
            let pending = request.get_or_insert_with(PendingBuild::default);
            if !pending.gate.get(|| false) {
                let frame = LoaderFrame::pending(&pending.gate);
                self.pending
                    .replace(request.map(|build| (candidate, build)));
                return Ok(waiting(frame));
            }
        }

        let value = stored.unwrap_or_else(|| {
            let value = Rc::new(T::default());
            self.instance.replace(Some((candidate, value.clone())));
            value
        });
        if let Some(mut pending) = request
            && (deferred || pending.started)
        {
            const STEPS_PER_FRAME: usize = 8;
            let deadline = deferred.then(|| Instant::now() + Duration::from_millis(2));
            let mut remaining = STEPS_PER_FRAME;
            if !pending.started {
                if let Err(error) = pending.build.scope(|| prepare(&value)) {
                    self.instance.take();
                    return Err(error);
                }
                pending.started = true;
                remaining -= 1;
            }
            match pending.build.advance(deadline, remaining) {
                Ok(true) => {}
                Ok(false) => {
                    pending.gate = Rc::default();
                    let frame = LoaderFrame::pending(&pending.gate);
                    self.pending.replace(Some((candidate, pending)));
                    return Ok(waiting(frame));
                }
                Err(error) => {
                    self.instance.take();
                    return Err(build_error(error));
                }
            }
        } else if prepare_sync {
            if let Err(error) = prepare(&value) {
                self.instance.take();
                return Err(error);
            }
        }
        let output = ready(&value)?;
        self.mounted.set_if_changed(Some(candidate));
        Ok(output)
    }

    pub fn clear(&self, candidate: usize) {
        if self
            .instance
            .borrow()
            .as_ref()
            .is_some_and(|(key, _)| *key == candidate)
        {
            self.instance.take();
            self.handle.set(0);
            self.mounted.set_if_changed(None);
        }
        if self
            .pending
            .borrow()
            .as_ref()
            .is_some_and(|(key, _)| *key == candidate)
        {
            self.pending.take();
        }
    }
}

/// A weak reference to a Loader candidate. Unmounting invalidates the handle.
pub struct LoaderItem<T> {
    mount: Weak<dyn Any>,
    component: crate::WeakComponent<T>,
}

impl<T: 'static> LoaderItem<T> {
    pub(crate) fn with_mount(mount: Weak<dyn Any>, component: crate::WeakComponent<T>) -> Self {
        Self { mount, component }
    }

    /// Obtain the component while its original mount remains live.
    pub fn upgrade(&self) -> Option<T> {
        let _mount = self.mount.upgrade()?;
        self.component.upgrade()
    }

    #[doc(hidden)]
    pub fn cast<U: 'static>(self) -> Option<LoaderItem<U>> {
        let component: Box<dyn Any> = Box::new(self.component);
        Some(LoaderItem {
            mount: self.mount,
            component: *component.downcast::<crate::WeakComponent<U>>().ok()?,
        })
    }
}

impl<T> Clone for LoaderItem<T> {
    fn clone(&self) -> Self {
        Self {
            mount: self.mount.clone(),
            component: self.component.clone(),
        }
    }
}

/// A scene can release the pending request only while its Loader still owns it.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct LoaderFrame(Weak<Property<bool>>);

impl LoaderFrame {
    pub(crate) fn pending(gate: &Rc<Property<bool>>) -> Self {
        gate.get(|| false);
        Self(Rc::downgrade(gate))
    }

    fn finish(&self) -> bool {
        let Some(gate) = self.0.upgrade() else {
            return false;
        };
        if gate.cached_value() == Some(true) {
            return false;
        }
        gate.set(true);
        true
    }
}

impl PartialEq for LoaderFrame {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

#[doc(hidden)]
pub fn finish_loader_frame(scene: &Node) -> bool {
    let mut advanced = scene
        .metadata
        .services
        .loader_frame
        .as_ref()
        .is_some_and(LoaderFrame::finish);
    for frame in scene.scene_loader_frames() {
        advanced |= frame.finish();
    }
    for (_, child) in scene.materialized_children() {
        advanced |= finish_loader_frame(child);
    }
    advanced
}

/// Identity and pending notification for an instance owned by a Loader.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct LoaderMount {
    state: Rc<MountState>,
    pub(crate) key: RowKey,
}

#[derive(Clone, Debug)]
pub(crate) struct LoaderMountTarget {
    pub(crate) key: RowKey,
    state: Weak<MountState>,
}

#[derive(Debug)]
struct MountState {
    pending: Cell<bool>,
    scene: RefCell<Option<Box<crate::scene3d::hierarchy::SceneLoaderCache>>>,
}

impl PartialEq for LoaderMountTarget {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl LoaderMountTarget {
    pub(crate) fn resolve(&self) -> Option<LoaderMount> {
        Some(LoaderMount {
            key: self.key,
            state: self.state.upgrade()?,
        })
    }
}

impl LoaderMount {
    #[doc(hidden)]
    pub fn prepare_scene(
        &self,
        scene: std::sync::Arc<crate::scene3d::SceneModel>,
    ) -> std::sync::Arc<crate::scene3d::SceneModel> {
        self.place_scene(scene, Default::default())
    }

    #[doc(hidden)]
    pub fn place_scene(
        &self,
        scene: std::sync::Arc<crate::scene3d::SceneModel>,
        placement: crate::scene3d::SceneLoaderTransform,
    ) -> std::sync::Arc<crate::scene3d::SceneModel> {
        self.place_scene_with_appearance(scene, placement.into())
    }

    #[doc(hidden)]
    pub fn place_scene_with_appearance(
        &self,
        scene: std::sync::Arc<crate::scene3d::SceneModel>,
        placement: crate::scene3d::SceneMountPlacement,
    ) -> std::sync::Arc<crate::scene3d::SceneModel> {
        self.state
            .scene
            .borrow_mut()
            .get_or_insert_with(Box::default)
            .project(&scene, self.key.row, placement)
    }

    pub(crate) fn downgrade(&self) -> LoaderMountTarget {
        LoaderMountTarget {
            key: self.key,
            state: Rc::downgrade(&self.state),
        }
    }
}

impl Default for LoaderMount {
    fn default() -> Self {
        static NEXT_MOUNT: AtomicU64 = AtomicU64::new(1);
        Self {
            state: Rc::new(MountState {
                pending: Cell::new(true),
                scene: RefCell::default(),
            }),
            key: RowKey {
                model: 0,
                row: NEXT_MOUNT.fetch_add(1, Ordering::Relaxed),
                scope: 0,
            },
        }
    }
}

/// Commit visual and spatial loader changes through the same delivery path.
/// Only slots with an unloaded handler need this history.
#[doc(hidden)]
#[derive(Default)]
pub struct LoaderLifecycle(OnceCell<Rc<LoaderHistory>>);

#[derive(Default)]
struct LoaderHistory {
    prepared: Cell<Option<RowKey>>,
    committed: Cell<Option<RowKey>>,
}

impl LoaderLifecycle {
    // Preparing a scene can be speculative. A request that never reached a
    // committed scene must not produce an unload. Keep only weak references.
    fn transition(&self, mount: Option<&LoaderMount>) -> Option<impl Fn() -> bool + 'static> {
        let history = self.0.get_or_init(Rc::default);
        let key = mount.map(|item| item.key);
        history.prepared.set(key);
        if history.committed.get() == key {
            return None;
        }
        let target = mount.map(LoaderMount::downgrade);
        let history = Rc::downgrade(history);
        Some(move || {
            let Some(history) = history.upgrade() else {
                return false;
            };
            if history.prepared.get() != key
                || history.committed.get() == key
                || target
                    .as_ref()
                    .is_some_and(|mount| mount.resolve().is_none())
            {
                return false;
            }
            // Report the outgoing mount first. If the handler dirties the
            // scene, delivery resumes against the new selection on the next
            // commit, never publishing an intermediate mount.
            if history.committed.take().is_some() {
                return true;
            }
            history.committed.set(key);
            false
        })
    }

    pub fn watch_loader(&self, node: &mut Node) {
        let mount = loader_child(node);
        if let Some(deliver) = self.transition(mount.as_ref()) {
            node.push_scene_delegate_commit(crate::SceneDelegateCommit::loader_unload(deliver));
        }
    }
}

fn loader_child(node: &Node) -> Option<LoaderMount> {
    node.children
        .iter()
        .find_map(|candidate| candidate.children.first()?.loader_mount())
}

/// Deferred work and a pending mount notification for a nonvisual 3D loader.
#[doc(hidden)]
#[derive(Default)]
pub struct SceneLoaderRegistration {
    frame: Option<LoaderFrame>,
    mount: Option<LoaderMount>,
}

impl SceneLoaderRegistration {
    pub(crate) fn waiting(frame: LoaderFrame) -> Self {
        Self {
            frame: Some(frame),
            mount: None,
        }
    }

    pub(crate) fn mounted(mount: LoaderMount) -> Self {
        Self {
            frame: None,
            mount: Some(mount),
        }
    }

    pub fn watch_unload(
        &self,
        node: &mut Node,
        lifecycle: &LoaderLifecycle,
        unloaded: impl Fn() + 'static,
    ) {
        if let Some(deliver) = lifecycle.transition(self.mount.as_ref()) {
            node.push_scene_delegate_commit(crate::SceneDelegateCommit::delivery(move || {
                if !deliver() {
                    return false;
                }
                unloaded();
                true
            }));
        }
    }

    pub fn attach(self, node: &mut Node, loaded: Option<impl Fn() + 'static>) {
        if let Some(frame) = self.frame {
            node.push_scene_loader_frame(frame);
        }
        if let (Some(mount), Some(loaded)) = (self.mount, loaded)
            && mount.state.pending.get()
        {
            let mount = mount.downgrade();
            node.push_scene_delegate_commit(crate::SceneDelegateCommit::delivery(move || {
                if mount
                    .resolve()
                    .is_some_and(|state| state.state.pending.replace(false))
                {
                    loaded();
                    true
                } else {
                    false
                }
            }));
        }
    }
}

impl PartialEq for LoaderMount {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// Retry a commit invalidated by layout or a lifecycle callback, always
/// against a newly prepared frame. Do not advance clocks or deferred loads
/// here. Hosts that exhaust the budget must resume on a later frame.
#[doc(hidden)]
#[must_use]
pub fn settle_scene(mut commit: impl FnMut(usize) -> bool) -> bool {
    const MAX_PASSES: usize = 8;
    (0..MAX_PASSES).any(&mut commit)
}

/// Dispatch mount notifications from a committed scene. A handler can change
/// the selected component, so let the host prepare a fresh scene on mutation.
/// Returns whether the entire scene was visited.
#[doc(hidden)]
pub fn dispatch_loader_events(ui: &mut (impl Component + ?Sized), scene: &Node) -> bool {
    fn walk(
        ui: &mut (impl Component + ?Sized),
        scene: &Node,
        node: &Node,
        path: &mut Vec<usize>,
    ) -> bool {
        for commit in node.scene_delegate_commits() {
            while let Some(event) = commit.deliver_one() {
                if matches!(
                    event,
                    crate::scene3d::hierarchy::delegate_events::CommitEvent::LoaderUnloaded
                ) {
                    ui.dispatch_at(scene, path, "unloaded");
                }
                if ui.scene_dirty() {
                    return false;
                }
            }
        }
        if node.kind == ItemKind::Loader
            && loader_child(node).is_some_and(|mount| mount.state.pending.replace(false))
        {
            ui.dispatch_at(scene, path, "loaded");
            if ui.scene_dirty() {
                return false;
            }
        }
        if node.kind == ItemKind::DynamicContainer {
            for child in &node.children {
                if child
                    .loader_mount()
                    .is_some_and(|mount| mount.state.pending.replace(false))
                {
                    ui.dispatch_at(scene, path, "mounted");
                    if ui.scene_dirty() {
                        return false;
                    }
                }
            }
        }
        for (index, child) in node.materialized_children() {
            path.push(index);
            let visited = walk(ui, scene, child, path);
            path.pop();
            if !visited {
                return false;
            }
        }
        true
    }
    !ui.scene_dirty() && walk(ui, scene, scene, &mut Vec::new())
}

/// Keep the route to a Loader candidate while laying out its single child.
#[doc(hidden)]
pub fn loader_candidate_scene(children: Vec<Node>) -> Node {
    if children.is_empty() {
        return Node::hidden();
    }
    let mut node = Node::new("LoaderCandidate", None);
    node.children = children;
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unloads_only_follow_committed_mounts_and_stale_preparations_cannot_replay() {
        let lifecycle = LoaderLifecycle::default();
        let first = LoaderMount::default();
        let second = LoaderMount::default();
        let discarded = lifecycle.transition(Some(&first)).unwrap();
        let now = lifecycle.transition(Some(&second)).unwrap();
        assert!(!discarded());
        assert!(!now()); // First committed mount.
        assert!(lifecycle.transition(Some(&second)).is_none());

        let stale_empty = lifecycle.transition(None).unwrap();
        let switching = lifecycle.transition(Some(&first)).unwrap();
        assert!(!stale_empty());
        assert!(switching()); // The second mount left.
        // Simulate a callback abandoning the replacement before its load.
        assert!(lifecycle.transition(None).is_none());
        assert!(!switching());
        assert!(!stale_empty());
        let fresh = lifecycle.transition(Some(&first)).unwrap();
        assert!(!fresh());
        let removed = lifecycle.transition(None).unwrap();
        assert!(removed());
        assert!(!removed());
    }

    #[test]
    fn switching_candidates_releases_previous_storage() {
        let slot = LoaderSlot::default();
        slot.render(0, false, |_: &usize| {}, |_: &usize| Node::hidden());
        let previous = Rc::downgrade(&slot.get::<usize>(0).unwrap());

        slot.render(
            1,
            false,
            |_: &String| {},
            |_: &String| {
                assert!(previous.upgrade().is_none());
                Node::hidden()
            },
        );
        slot.clear(0);
        assert!(slot.get::<String>(1).is_some());
        slot.clear(1);
        assert!(slot.get::<String>(1).is_none());
    }

    #[test]
    fn cancel_releases_partial_storage_and_discards_remaining_jobs() {
        let slot = LoaderSlot::default();
        let partial = RefCell::new(Weak::new());
        let advance = || {
            slot.render(
                0,
                true,
                |state: &RefCell<Option<Rc<()>>>| {
                    let marker = Rc::new(());
                    partial.replace(Rc::downgrade(&marker));
                    state.replace(Some(marker));
                    let build = LoaderBuild::current().unwrap();
                    for _ in 0..32 {
                        build.enqueue(|| Ok(()));
                    }
                },
                |_| panic!("published partial candidate"),
            )
        };

        let waiting = advance();
        assert!(finish_loader_frame(&waiting));
        let building = advance();
        assert!(partial.borrow().upgrade().is_some());
        assert!(!slot.is_mounted(0));
        assert!(!finish_loader_frame(&waiting));
        slot.clear(0);
        assert!(partial.borrow().upgrade().is_none());
        assert!(!finish_loader_frame(&building));
    }

    #[test]
    fn superseded_frame_cannot_release_new_candidate() {
        let slot = LoaderSlot::default();
        let old = slot.render(0, true, |_: &usize| {}, |_: &usize| panic!("old mount"));
        let new = slot.render(1, true, |_: &usize| {}, |_: &usize| panic!("early mount"));
        assert!(!finish_loader_frame(&old));
        assert!(!slot.is_mounted(1));
        assert!(finish_loader_frame(&new));
        assert!(!slot.is_mounted(1));
        slot.render(1, true, |_: &usize| {}, |_: &usize| Node::hidden());
        assert!(slot.is_mounted(1));
    }
}
