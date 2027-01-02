//! Lazy property bindings with dynamically tracked dependencies.
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, HashMap, hash_map::Entry},
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
};

thread_local! {
    static INPUT_PATHS: RefCell<Vec<InputPath>> = const { RefCell::new(Vec::new()) };
    static EVALUATING: RefCell<EvaluationContext> = const {
        RefCell::new(EvaluationContext { binding: None, paint: None, watches: Vec::new(), projections: Vec::new() })
    };
}

#[derive(Default)]
struct InputPath {
    root_overrides: Vec<Weak<DependencyNode>>,
    availability: Option<Rc<ReadWatch>>,
    states: Vec<InputState>,
}

struct InputState {
    component: Weak<DependencyNode>,
    selector: Box<str>,
    selected: i64,
}

struct EvaluationContext {
    paint: Option<PaintReads>,
    binding: Option<Rc<DependencyNode>>,
    watches: Vec<Rc<ReadWatch>>,
    projections: Vec<HashMap<*const DependencyNode, Weak<DependencyNode>>>,
}

// Read only the direct inputs of a visual expression. The normal property
// graph propagates invalidation through computed values, including cache hits.
struct PaintReads {
    owner: *const DependencyNode,
    sources: RefCell<Vec<Weak<DependencyNode>>>,
}

/// UI-thread scope used by both generated and interpreted fixed declarations.
#[doc(hidden)]
pub struct RenderReadScope {
    previous: Option<PaintReads>,
}

#[derive(Clone, Debug)]
pub(crate) struct RenderInputs(Rc<[Weak<DependencyNode>]>);

impl RenderReadScope {
    pub fn begin() -> Self {
        EVALUATING.with(|current| {
            let mut current = current.borrow_mut();
            let owner = current
                .binding
                .as_ref()
                .map_or(std::ptr::null(), Rc::as_ptr);
            Self {
                previous: current.paint.replace(PaintReads {
                    owner,
                    sources: RefCell::default(),
                }),
            }
        })
    }
    pub fn finish(self, node: &mut crate::Node) {
        let sources = EVALUATING.with(|c| c.borrow_mut().paint.take());
        if let Some(reads) = sources {
            let sources = reads.sources.into_inner();
            node.set_render_inputs((!sources.is_empty()).then(|| RenderInputs(sources.into())));
        }
    }
}
impl Drop for RenderReadScope {
    fn drop(&mut self) {
        EVALUATING.with(|c| c.borrow_mut().paint = self.previous.take());
    }
}

impl crate::Node {
    #[doc(hidden)]
    pub fn same_render_inputs(&self, other: &Self) -> bool {
        match (self.render_inputs(), other.render_inputs()) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                Rc::ptr_eq(&a.0, &b.0)
                    || (a.0.len() == b.0.len()
                        && a.0.iter().zip(b.0.iter()).all(|(a, b)| Weak::ptr_eq(a, b)))
            }
            _ => false,
        }
    }

    #[doc(hidden)]
    pub fn watch_render_inputs(&self, wake: impl Fn() + 'static) -> Option<PropertyTracker> {
        let inputs = self.render_inputs()?;
        let tracker = PropertyTracker::new(wake);
        tracker.evaluate(|| {
            for dep in inputs.0.iter().filter_map(Weak::upgrade) {
                dep.track();
            }
        });
        Some(tracker)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadMode {
    Normal,
    ReuseOnly,
    Projected,
}

/// Observe writes to dependencies read while preparing a transaction.
#[derive(Default)]
pub(crate) struct ReadWatch {
    sources: RefCell<HashMap<*const DependencyNode, Weak<DependencyNode>>>,
    next_prune: Cell<usize>,
    changed: Cell<bool>,
    frozen: Cell<bool>,
}

impl ReadWatch {
    fn observe(&self, node: &Rc<DependencyNode>) {
        if self.frozen.get() {
            return;
        }
        let mut sources = self.sources.borrow_mut();
        if sources.len() >= self.next_prune.get() {
            sources.retain(|_, source| source.strong_count() != 0);
            self.next_prune.set(sources.len().saturating_mul(2).max(64));
        }
        let Entry::Vacant(entry) = sources.entry(Rc::as_ptr(node)) else {
            return;
        };
        entry.insert(Rc::downgrade(node));
        if node.dirty.get() && !node.pending.get() {
            return;
        }
        // Clean or conditionally invalidated bindings may reuse their value without reading their inputs again.
        let mut pending: Vec<_> = node
            .sources
            .borrow()
            .active_nodes()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        while let Some(node) = pending.pop() {
            if let Entry::Vacant(source) = sources.entry(Rc::as_ptr(&node)) {
                source.insert(Rc::downgrade(&node));
                if !node.dirty.get() || node.pending.get() {
                    pending.extend(
                        node.sources
                            .borrow()
                            .active_nodes()
                            .iter()
                            .filter_map(Weak::upgrade),
                    );
                }
            }
        }
    }

    fn invalidate(&self, source: *const DependencyNode) {
        if self.sources.borrow().contains_key(&source) {
            self.changed.set(true);
        }
    }

    pub(crate) fn changed(&self) -> bool {
        self.changed.get()
    }

    pub(crate) fn clear_changes(&self) {
        self.changed.set(false);
    }

    // Continue tracking writes to the existing dependencies without observing new reads.
    pub(crate) fn freeze(&self) {
        self.frozen.set(true);
    }

    pub(crate) fn without_new_reads<T>(&self, operation: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a Cell<bool>, bool);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _restore = Restore(&self.frozen, self.frozen.replace(true));
        operation()
    }
}

pub(crate) fn watch_reads<T>(operation: impl FnOnce(&ReadWatch) -> T) -> T {
    let watch = Rc::new(ReadWatch::default());
    with_read_watch(&watch, || operation(&watch))
}

pub(crate) fn with_read_watch<T>(watch: &Rc<ReadWatch>, operation: impl FnOnce() -> T) -> T {
    struct Scope;
    impl Drop for Scope {
        fn drop(&mut self) {
            EVALUATING.with(|context| context.borrow_mut().watches.pop());
        }
    }

    EVALUATING.with(|context| context.borrow_mut().watches.push(watch.clone()));
    let _scope = Scope;
    operation()
}

/// Synchronize a delegate's cached row without making the input depend on the whole row.
pub(crate) fn without_read_watches<T>(operation: impl FnOnce() -> T) -> T {
    struct Restore(Vec<Rc<ReadWatch>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            EVALUATING.with(|context| context.borrow_mut().watches = std::mem::take(&mut self.0));
        }
    }
    let _restore =
        Restore(EVALUATING.with(|context| std::mem::take(&mut context.borrow_mut().watches)));
    operation()
}

pub(crate) fn with_input_path<T>(operation: impl FnOnce() -> T) -> T {
    struct Scope;
    impl Drop for Scope {
        fn drop(&mut self) {
            INPUT_PATHS.with(|paths| paths.borrow_mut().pop());
        }
    }

    INPUT_PATHS.with(|paths| paths.borrow_mut().push(InputPath::default()));
    let _scope = Scope;
    operation()
}

pub(crate) fn track_input_availability<T>(check: impl FnOnce() -> T) -> T {
    let watch = INPUT_PATHS.with(|paths| {
        paths
            .borrow_mut()
            .last_mut()
            .map(|path| path.availability.get_or_insert_with(Rc::default).clone())
    });
    match watch {
        Some(watch) => with_read_watch(&watch, check),
        None => check(),
    }
}

/// Linked row writes revalidate availability while checking individual field conflicts separately.
pub(crate) fn input_path_is_current() -> bool {
    INPUT_PATHS.with(|paths| {
        paths
            .borrow()
            .last()
            .and_then(|path| path.availability.as_ref())
            .is_none_or(|watch| !watch.changed())
    })
}

const SOURCE_INDEX_THRESHOLD: usize = 64;

struct SourceIndex {
    slots: HashMap<*const DependencyNode, usize>,
}

enum SourceLink {
    Recorded,
    Install,
    DiscardUnread,
}

#[derive(Default)]
struct DependencySources {
    nodes: Vec<Weak<DependencyNode>>,
    index: Option<Box<SourceIndex>>,
    observed: usize,
}

impl DependencySources {
    fn begin_evaluation(&mut self) {
        self.observed = 0;
    }

    // Reconciliation keeps the inputs read in this evaluation in a prefix.
    // Retain existing reverse links for that prefix and discard the rest
    // once the evaluation ends.
    fn active_nodes(&self) -> &[Weak<DependencyNode>] {
        &self.nodes[..self.observed]
    }

    fn observes(&self, source: *const DependencyNode) -> bool {
        if let Some(index) = &self.index {
            index
                .slots
                .get(&source)
                .is_some_and(|slot| *slot < self.observed)
        } else {
            self.active_nodes()
                .iter()
                .any(|node| node.as_ptr() == source)
        }
    }

    fn observe(&mut self, node: &Rc<DependencyNode>) -> SourceLink {
        let address = Rc::as_ptr(node);
        let next = self.observed;
        if self
            .nodes
            .get(next)
            .is_some_and(|source| source.as_ptr() == address)
        {
            // Stable bindings usually read their inputs in the same order.
            self.observed += 1;
            return SourceLink::Recorded;
        }
        if let Some(index) = &mut self.index {
            return match index.slots.entry(address) {
                Entry::Occupied(mut entry) => {
                    let slot = *entry.get();
                    if slot >= next {
                        *entry.get_mut() = next;
                        self.nodes.swap(slot, next);
                        index.slots.insert(self.nodes[slot].as_ptr(), slot);
                        self.observed += 1;
                    }
                    SourceLink::Recorded
                }
                Entry::Vacant(entry) if next == self.nodes.len() => {
                    entry.insert(next);
                    self.nodes.push(Rc::downgrade(node));
                    self.observed += 1;
                    SourceLink::Install
                }
                // A new input can signal a branch switch. Drop the unread
                // suffix once instead of moving an old input for every new one.
                Entry::Vacant(_) => SourceLink::DiscardUnread,
            };
        }
        if let Some(slot) = self
            .nodes
            .iter()
            .position(|source| source.as_ptr() == address)
        {
            if slot >= next {
                self.nodes.swap(slot, next);
                self.observed += 1;
            }
            return SourceLink::Recorded;
        }
        // Keep the unread suffix available when a short binding moves to a
        // new branch. Moving a single pointer keeps reads compact.
        let last = self.nodes.len();
        self.nodes.push(Rc::downgrade(node));
        self.nodes.swap(next, last);
        self.observed += 1;
        if self.nodes.len() == SOURCE_INDEX_THRESHOLD {
            self.index = Some(Box::new(SourceIndex {
                slots: self
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, source)| (source.as_ptr(), i))
                    .collect(),
            }));
        }
        SourceLink::Install
    }

    fn discard_unread(&mut self) -> Vec<Weak<DependencyNode>> {
        if self.observed == self.nodes.len() {
            return Vec::new();
        }
        let stale = self.nodes.split_off(self.observed);
        if let Some(index) = &mut self.index {
            if self.observed < SOURCE_INDEX_THRESHOLD {
                self.index = None;
                self.nodes.shrink_to_fit();
            } else {
                for source in &stale {
                    index.slots.remove(&source.as_ptr());
                }
            }
        }
        stale
    }
}

// A tracker is a leaf, so its wake-up function can share the space normally
// used by the reverse links. Ordinary properties do not allocate a callback.
type Links = Vec<Weak<DependencyNode>>;
enum Dependents {
    Bindings(Links),
    Formula(Box<Formula>),
    Wake(Box<dyn Fn()>),
}

struct Formula {
    links: Links,
    refresh: Rc<dyn Fn()>,
}

impl Dependents {
    fn links_mut(&mut self) -> Option<&mut Links> {
        match self {
            Self::Bindings(links) => Some(links),
            Self::Formula(formula) => Some(&mut formula.links),
            Self::Wake(_) => None,
        }
    }
}

impl Default for Dependents {
    fn default() -> Self {
        Self::Bindings(Vec::new())
    }
}

#[derive(Default)]
struct DependencyNode {
    label: OnceCell<std::borrow::Cow<'static, str>>,
    changes_only: bool,
    formula: bool,
    dirty: Cell<bool>,
    // A formula further upstream may still yield its previous result.
    pending: Cell<bool>,
    validating: Cell<bool>,
    evaluating: Cell<bool>,
    sources: RefCell<DependencySources>,
    dependents: RefCell<Dependents>,
}

impl DependencyNode {
    fn track(self: &Rc<Self>) -> ReadMode {
        EVALUATING.with(|current| {
            let current = current.borrow();
            if current.paint.is_none()
                && current.projections.is_empty()
                && current.watches.is_empty()
            {
                let Some(binding) = current.binding.as_ref() else {
                    return ReadMode::Normal;
                };
                let mut sources = binding.sources.borrow_mut();
                if sources
                    .nodes
                    .get(sources.observed)
                    .is_some_and(|node| node.as_ptr() == Rc::as_ptr(self))
                {
                    sources.observed += 1;
                    return ReadMode::Normal;
                }
            }
            let mode = if current.projections.is_empty() {
                ReadMode::Normal
            } else if current
                .projections
                .iter()
                .any(|set| set.contains_key(&Rc::as_ptr(self)))
            {
                ReadMode::Projected
            } else {
                ReadMode::ReuseOnly
            };
            if let Some(reads) = &current.paint
                && mode == ReadMode::Normal
                && current
                    .binding
                    .as_ref()
                    .map_or(std::ptr::null(), Rc::as_ptr)
                    == reads.owner
                && Rc::as_ptr(self) != reads.owner
            {
                let mut sources = reads.sources.borrow_mut();
                if !sources
                    .last()
                    .is_some_and(|w| w.as_ptr() == Rc::as_ptr(self))
                {
                    sources.push(Rc::downgrade(self));
                }
            }
            for watch in &current.watches {
                watch.observe(self);
            }
            let Some(binding) = current.binding.as_ref() else {
                return mode;
            };
            if Rc::ptr_eq(self, binding) {
                return mode;
            }
            let link = binding.sources.borrow_mut().observe(self);
            let install = match link {
                SourceLink::Recorded => false,
                SourceLink::Install => true,
                SourceLink::DiscardUnread => {
                    let unread = binding.sources.borrow_mut().discard_unread();
                    binding.unlink_sources(unread);
                    matches!(
                        binding.sources.borrow_mut().observe(self),
                        SourceLink::Install
                    )
                }
            };
            if install && let Some(links) = self.dependents.borrow_mut().links_mut() {
                links.push(Rc::downgrade(binding));
            }
            mode
        })
    }

    fn detach(&self) {
        if self.sources.borrow().nodes.is_empty() {
            return;
        }
        self.unlink_sources(self.sources.take().nodes);
    }

    fn unlink_sources(&self, sources: Vec<Weak<Self>>) {
        let address = self as *const Self;
        for source in sources {
            if let Some(source) = source.upgrade()
                && let Some(links) = source.dependents.borrow_mut().links_mut()
            {
                links.retain(|binding| binding.as_ptr() != address);
            }
        }
    }

    fn observes_source(&self, source: *const Self) -> bool {
        // The unobserved suffix during reevaluation retains reverse links
        // for reuse. It does not participate in the current binding.
        !self.evaluating.get() || self.sources.borrow().observes(source)
    }

    fn push_dependents(&self, mut push: impl FnMut(Rc<Self>), invalidate: bool) {
        let mut downstream = self.dependents.borrow_mut();
        let links = match &mut *downstream {
            Dependents::Bindings(links) => links,
            Dependents::Formula(formula) => &mut formula.links,
            Dependents::Wake(wake) => {
                if invalidate {
                    wake();
                }
                return;
            }
        };
        let source = std::ptr::from_ref(self);
        links.retain(|weak| {
            if let Some(binding) = weak.upgrade() {
                if binding.observes_source(source) {
                    push(binding);
                }
                true
            } else {
                false
            }
        });
    }

    fn notify(&self) {
        EVALUATING.with(|context| {
            let address = std::ptr::from_ref(self);
            for watch in &context.borrow().watches {
                watch.invalidate(address);
            }
            INPUT_PATHS.with(|paths| {
                for path in paths.borrow().iter() {
                    if let Some(watch) = &path.availability {
                        watch.invalidate(address);
                    }
                }
            });
        });
        self.invalidate_dependents();
    }

    fn invalidate_dependents(&self) {
        self.propagate(false);
    }

    /// A direct write can supersede an earlier conditional invalidation.
    /// Already scheduled trackers receive just one wake per evaluation.
    #[inline]
    fn invalidate_from(&self, cause: &Self, conditional: bool) -> Option<(bool, bool)> {
        let conditional = conditional && !self.evaluating.get() && !self.validating.get();
        let fresh = !self.dirty.replace(true);
        if !fresh && (conditional || !self.pending.get()) {
            return None;
        }
        self.pending.set(conditional);
        if fresh && let Some(name) = self.label.get() {
            crate::update_profile::record(
                "invalidate",
                name,
                cause.label.get().map(|n| n.as_ref()),
            );
        }
        (fresh || !self.formula).then_some((conditional || self.formula, fresh))
    }

    fn propagate(&self, resolved: bool) {
        // Revalidation confirms an already announced change. Every active
        // ancestor on this read path will consume the new value, even when
        // several cached bindings intervene. A new write still invalidates
        // any active observer that has already read the edited source.
        // A single chain needs no pending queue or link compaction. At the
        // first branch switch to the iterative LIFO walk, keeping wake order.
        let mut source = self;
        let mut current;
        let mut conditional = false;
        let mut wake = false;
        loop {
            let next = {
                let downstream = source.dependents.borrow();
                let links = match &*downstream {
                    Dependents::Bindings(links) => links,
                    Dependents::Formula(formula) => &formula.links,
                    Dependents::Wake(callback) => {
                        if wake {
                            callback();
                        }
                        return;
                    }
                };
                match links.as_slice() {
                    [] => return,
                    [only] => only.upgrade(),
                    _ => None,
                }
            };
            let Some(next) = next else {
                return self.propagate_branch(source, resolved, conditional, wake);
            };
            if next.evaluating.get()
                && (resolved || !next.observes_source(std::ptr::from_ref(source)))
            {
                return;
            }
            let Some(flags) = next.invalidate_from(self, conditional) else {
                return;
            };
            (conditional, wake) = flags;
            current = next;
            source = &current;
        }
    }

    fn propagate_branch(&self, source: &Self, resolved: bool, conditional: bool, wake: bool) {
        let mut pending = Vec::new();
        source.push_dependents(|node| pending.push((node, conditional)), wake);
        while let Some((binding, conditional)) = pending.pop() {
            if resolved && binding.evaluating.get() {
                continue;
            }
            if let Some((conditional, wake)) = binding.invalidate_from(self, conditional) {
                binding.push_dependents(|n| pending.push((n, conditional)), wake);
            }
        }
    }

    fn validate(&self, depth: usize, refresh: bool) {
        if !self.pending.get() {
            return;
        }
        // Never evaluate on a write, in a projected stack frame, or through a
        // partially evaluated branch. A deep chain can always recompute.
        if depth == 64 || self.validating.replace(true) {
            if !refresh {
                return;
            }
            self.pending.set(false);
            self.propagate(true);
            return;
        }
        struct Restore<'a>(&'a Cell<bool>);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        let _restore = Restore(&self.validating);
        let count = self.sources.borrow().active_nodes().len();
        for i in 0..count {
            let source = self
                .sources
                .borrow()
                .active_nodes()
                .get(i)
                .and_then(Weak::upgrade);
            let Some(source) = source else { continue };
            if !source.dirty.get() || (!source.pending.get() && !source.formula) {
                continue;
            }
            if source.pending.get() {
                source.validate(depth + 1, refresh);
            }
            // Observer and diagnostic queries are side effect free. They
            // may retire proven hits, but cannot evaluate a host expression.
            if !refresh && source.dirty.get() {
                return;
            }
            if source.dirty.get() && source.formula && !source.evaluating.get() {
                source.refresh_formula();
            }
            if !self.pending.get() {
                return;
            }
            if source.dirty.get() {
                // A stale owner or failed refresh cannot certify a cache hit.
                self.pending.set(false);
                self.propagate(true);
                return;
            }
        }
        if self.pending.replace(false) {
            self.dirty.set(false);
        }
    }

    fn refresh_formula(&self) {
        let callback = match &*self.dependents.borrow() {
            Dependents::Formula(formula) => formula.refresh.clone(),
            _ => return,
        };
        // The caller subscribed to the consumer, not to its transitive sources.
        struct Restore(Option<Rc<DependencyNode>>, Option<PaintReads>);
        impl Drop for Restore {
            fn drop(&mut self) {
                EVALUATING.with(|ctx| {
                    let mut ctx = ctx.borrow_mut();
                    ctx.binding = self.0.take();
                    ctx.paint = self.1.take();
                });
            }
        }
        let _restore = EVALUATING.with(|ctx| {
            let mut ctx = ctx.borrow_mut();
            if ctx.binding.is_none() && ctx.paint.is_none() {
                None
            } else {
                Some(Restore(ctx.binding.take(), ctx.paint.take()))
            }
        });
        callback();
    }

    fn evaluate<T>(self: &Rc<Self>, binding: impl FnOnce() -> T) -> T {
        self.sources.borrow_mut().begin_evaluation();
        self.pending.set(false);
        self.evaluating.set(true);
        self.dirty.set(false);
        let mut evaluation = Evaluation {
            node: self,
            previous: EVALUATING.with(|current| current.borrow_mut().binding.replace(self.clone())),
            completed: false,
        };
        let value = binding();
        evaluation.completed = true;
        value
    }
}

impl Drop for DependencyNode {
    fn drop(&mut self) {
        self.detach();
        // Weak property reads must notice disappearance. A copied scene input
        // only watches for edits: releasing its temporary storage isn't an edit.
        if !self.changes_only {
            self.invalidate_dependents();
        }
    }
}

struct Evaluation<'a> {
    node: &'a DependencyNode,
    previous: Option<Rc<DependencyNode>>,
    completed: bool,
}

impl Drop for Evaluation<'_> {
    fn drop(&mut self) {
        EVALUATING.with(|current| {
            current.borrow_mut().binding = self.previous.take();
        });
        let stale = {
            let mut sources = self.node.sources.borrow_mut();
            (sources.observed < sources.nodes.len()).then(|| sources.discard_unread())
        };
        if let Some(stale) = stale {
            self.node.unlink_sources(stale);
        }
        self.node.evaluating.set(false);
        if !self.completed && !self.node.dirty.replace(true) {
            self.node.notify();
        }
    }
}

/// Tracks the properties and model rows read by a host expression.
///
/// The first invalidation after each evaluation calls `wake` once. The
/// callback runs during dependency invalidation and must only schedule work.
/// Re-evaluate on the next UI turn, outside the write or scene transaction.
/// Dropping the tracker detaches its dependencies.
pub struct PropertyTracker(Rc<DependencyNode>);

impl PropertyTracker {
    pub fn new(wake: impl Fn() + 'static) -> Self {
        let node = DependencyNode::default();
        node.dependents.replace(Dependents::Wake(Box::new(wake)));
        node.dirty.set(true);
        Self(Rc::new(node))
    }

    pub fn is_dirty(&self) -> bool {
        if self.0.pending.get() && EVALUATING.with(|ctx| ctx.borrow().projections.is_empty()) {
            self.0.validate(0, false);
        }
        self.0.dirty.get()
    }

    /// Replace the tracked dependencies with only the reads in this call.
    pub fn evaluate<T>(&self, read: impl FnOnce() -> T) -> T {
        assert!(!self.0.evaluating.get(), "recursive property tracking");
        self.0.evaluate(read)
    }
}

/// A dependency on mutable state that is stored outside a property.
#[derive(Default)]
pub struct ChangeSignal(Rc<DependencyNode>);

impl ChangeSignal {
    pub(crate) fn changes_only() -> Self {
        let mut node = DependencyNode::default();
        node.changes_only = true;
        Self(Rc::new(node))
    }

    pub(crate) fn is_tracking() -> bool {
        EVALUATING.with(|current| {
            let current = current.borrow();
            current.binding.is_some() || !current.watches.is_empty()
        })
    }

    /// Whether a live binding or input observer currently reads this signal.
    /// Reading this flag does not create a dependency.
    #[doc(hidden)]
    pub fn has_observers(&self) -> bool {
        let address = Rc::as_ptr(&self.0);
        let downstream = self.0.dependents.borrow();
        let Dependents::Bindings(links) = &*downstream else {
            return false;
        };
        links.iter().any(|weak| {
            weak.upgrade()
                .is_some_and(|binding| binding.observes_source(address))
        }) || EVALUATING.with(|context| {
            context
                .borrow()
                .watches
                .iter()
                .any(|watch| watch.sources.borrow().contains_key(&address))
        })
    }

    pub fn track(&self) {
        self.0.track();
    }

    pub fn notify(&self) {
        self.0.notify();
    }
}

/// Identity of an element slot for the lifetime of its owning instance.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MountedItemId(u64);

impl MountedItemId {
    pub(crate) fn allocate() -> Self {
        static NEXT_ITEM: AtomicU64 = AtomicU64::new(1);
        Self(NEXT_ITEM.fetch_add(1, Ordering::Relaxed))
    }

    #[doc(hidden)]
    pub fn raw(self) -> u64 {
        self.0
    }

    pub(crate) fn from_spatial_row(key: crate::RowKey) -> Option<Self> {
        (key.model == 0).then_some(Self(key.row))
    }
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct MountedItem {
    id: MountedItemId,
    owner: Weak<ItemOwner>,
}

impl PartialEq for MountedItem {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ItemLayoutServices {
    pub(crate) list_rows: Option<crate::ListRowRenderer>,
    pub(crate) list_sections: Option<crate::ListSectionRenderer>,
    pub(crate) choice_options: Option<crate::ComboOptionRenderer>,
}

pub(crate) struct ItemOwner {
    id: MountedItemId,
    pub(crate) services: OnceCell<Box<RefCell<ItemLayoutServices>>>,
    pub(crate) input: OnceCell<Box<RefCell<crate::ItemInputBindings>>>,
    pub(crate) physics_transitions: OnceCell<Rc<crate::scene3d::PhysicsTransitionRoute>>,
    pub(crate) area_2d: OnceCell<crate::scene::area_2d::Area2DListener>,
    pub(crate) area_2d_occupancy: OnceCell<Property<Rc<[crate::Area2DContact]>>>,
    pub(crate) scene_attachment:
        OnceCell<Box<RefCell<crate::scene3d::hierarchy::SceneAttachmentCache>>>,
    pub(crate) spatial_samples: OnceCell<Box<crate::scene3d::hierarchy::SpatialSamples>>,
    pub(crate) spatial_panel: OnceCell<Box<RefCell<crate::scene3d::SpatialPanelSource>>>,
    pub(crate) window: OnceCell<Box<RefCell<Option<Rc<crate::WindowRegistrations>>>>>,
}

impl Drop for ItemOwner {
    fn drop(&mut self) {
        if self.spatial_panel.get().is_some() {
            crate::scene3d::unregister_spatial_panel(self.id);
        }
    }
}

impl MountedItem {
    pub(crate) fn owner(&self) -> Option<Rc<ItemOwner>> {
        self.owner.upgrade()
    }

    pub fn id(&self) -> MountedItemId {
        self.id
    }

    pub fn is_live(&self) -> bool {
        self.owner.strong_count() != 0
    }

    pub fn publishes(&self, registrations: &Rc<crate::WindowRegistrations>) -> bool {
        self.owner().is_some_and(|owner| {
            owner.window.get().is_some_and(|slot| {
                slot.borrow()
                    .as_ref()
                    .is_some_and(|current| Rc::ptr_eq(current, registrations))
            })
        })
    }
}

/// Owns element identities for a component instance or repeated row.
#[doc(hidden)]
#[derive(Default)]
pub struct ItemMounts(RefCell<BTreeMap<Box<str>, Rc<ItemOwner>>>);

impl ItemMounts {
    pub(crate) fn item(&self, slot: &str) -> MountedItem {
        let entry = |owner: &Rc<ItemOwner>| MountedItem {
            id: owner.id,
            owner: Rc::downgrade(owner),
        };
        if let Some(owner) = self.0.borrow().get(slot) {
            return entry(owner);
        }
        let owner = Rc::new(ItemOwner {
            id: MountedItemId::allocate(),
            services: OnceCell::new(),
            input: OnceCell::new(),
            physics_transitions: OnceCell::new(),
            area_2d: OnceCell::new(),
            area_2d_occupancy: OnceCell::new(),
            scene_attachment: OnceCell::new(),
            spatial_samples: OnceCell::new(),
            spatial_panel: OnceCell::new(),
            window: OnceCell::new(),
        });
        let item = entry(&owner);
        self.0.borrow_mut().insert(slot.into(), owner);
        item
    }
}

// Delay construction *and* link the destructor through the allocation. An
// ordinary OnceCell<T> still pulls every game service's Drop implementation
// into applications that never create one (notably small browser UIs).
#[derive(Default)]
pub(crate) struct ComponentService<T>(OnceCell<Box<dyn std::borrow::Borrow<T>>>);

impl<T: Default + 'static> ComponentService<T> {
    pub(crate) fn get(&self) -> &T {
        self.0.get_or_init(|| Box::<T>::default()).as_ref().borrow()
    }
}

/// A dependency on the lifetime of a component that owns a weak binding.
#[doc(hidden)]
#[derive(Default)]
pub struct ComponentLifetime {
    item_mounts: ItemMounts,
    loader_mount: OnceCell<crate::LoaderMount>,
    physics: ComponentService<crate::scene3d::physics::PhysicsBodyScope>,
    pub(crate) spawn: ComponentService<crate::world::SpawnContext>,
    pub(crate) services: OnceCell<Box<crate::world::bridge::NativeServices>>,
    signal: OnceCell<ChangeSignal>,
    pub(crate) weak: crate::event_loop::WeakRegistration,
}

impl ComponentLifetime {
    #[doc(hidden)]
    pub fn sync_owned_bodies(
        &self,
        world: &crate::PhysicsWorld3D,
        bodies: Vec<crate::PhysicsBodySpec>,
        group: &str,
        imported: impl Fn(&str) -> Option<crate::scene3d::MeshAsset>,
    ) -> bool {
        self.physics.get().sync(world, bodies, group, imported)
    }

    #[doc(hidden)]
    pub fn sync_owned_body_records(
        &self,
        world: &crate::PhysicsWorld3D,
        bodies: &crate::RecordList,
        group: &str,
        imported: impl Fn(&str) -> Option<crate::scene3d::MeshAsset>,
    ) -> bool {
        self.physics
            .get()
            .sync_records(world, bodies, group, imported)
    }

    #[doc(hidden)]
    pub fn sync_owned_scene(
        &self,
        world: &crate::PhysicsWorld3D,
        bodies: Vec<crate::PhysicsBodySpec>,
        joints: Vec<crate::PhysicsJointSpec>,
        group: &str,
        imported: impl Fn(&str) -> Option<crate::scene3d::MeshAsset>,
    ) -> bool {
        self.physics
            .get()
            .reconcile(world, bodies, Some(joints), group, imported)
    }

    #[doc(hidden)]
    pub fn sync_owned_scene_records(
        &self,
        world: &crate::PhysicsWorld3D,
        bodies: &crate::RecordList,
        joints: &crate::RecordList,
        group: &str,
        imported: impl Fn(&str) -> Option<crate::scene3d::MeshAsset>,
    ) -> bool {
        self.physics
            .get()
            .sync_scene_records(world, bodies, joints, group, imported)
    }
}
impl ComponentLifetime {
    #[doc(hidden)]
    pub fn item_mounts(&self) -> &ItemMounts {
        &self.item_mounts
    }

    #[doc(hidden)]
    pub fn loader_mount(&self) -> &crate::LoaderMount {
        self.loader_mount.get_or_init(crate::LoaderMount::default)
    }

    pub fn track(&self) {
        self.signal.get_or_init(ChangeSignal::default).track();
    }

    /// Share the selected case between availability checks and input preparation.
    #[doc(hidden)]
    pub fn try_input_state<E>(
        &self,
        selector: &str,
        read: impl FnOnce() -> Result<i64, E>,
    ) -> Result<i64, E> {
        let component = &self.signal.get_or_init(ChangeSignal::default).0;
        let cached = INPUT_PATHS.with(|paths| {
            paths.borrow().last()?.states.iter().find_map(|entry| {
                (entry.component.as_ptr() == Rc::as_ptr(component)
                    && entry.selector.as_ref() == selector)
                    .then_some(entry.selected)
            })
        });
        if let Some(selected) = cached {
            return Ok(selected);
        }
        let selected = read()?;
        INPUT_PATHS.with(|paths| {
            if let Some(path) = paths.borrow_mut().last_mut() {
                path.states.push(InputState {
                    component: Rc::downgrade(component),
                    selector: selector.into(),
                    selected,
                });
            }
        });
        Ok(selected)
    }

    #[doc(hidden)]
    pub fn input_state(&self, selector: &str, read: impl FnOnce() -> i64) -> i64 {
        self.try_input_state(selector, || Ok::<_, std::convert::Infallible>(read()))
            .unwrap_or_else(|error| match error {})
    }

    pub(crate) fn record_input_root_override(&self) {
        let signal = self.signal.get_or_init(ChangeSignal::default);
        INPUT_PATHS.with(|paths| {
            if let Some(path) = paths.borrow_mut().last_mut() {
                path.root_overrides.push(Rc::downgrade(&signal.0));
            }
        });
    }

    /// Read the effective root visibility while a routed input writes through a linked property.
    #[doc(hidden)]
    pub fn try_input_root_visible<E>(
        &self,
        visible: impl FnOnce() -> Result<bool, E>,
    ) -> Result<bool, E> {
        let overridden = self.signal.get().is_some_and(|signal| {
            INPUT_PATHS.with(|paths| {
                paths.borrow().last().is_some_and(|path| {
                    path.root_overrides
                        .iter()
                        .any(|owner| owner.as_ptr() == Rc::as_ptr(&signal.0))
                })
            })
        });
        if overridden { Ok(true) } else { visible() }
    }

    #[doc(hidden)]
    pub fn input_root_visible(&self, visible: impl FnOnce() -> bool) -> bool {
        self.try_input_root_visible(|| Ok::<_, std::convert::Infallible>(visible()))
            .unwrap_or_else(|error| match error {})
    }
}

enum PropertyValue<T> {
    Owned(T),
    Shared(Rc<T>),
}

impl<T> PropertyValue<T> {
    fn value(&self) -> &T {
        match self {
            Self::Owned(value) => value,
            Self::Shared(value) => value,
        }
    }

    fn into_shared(self) -> Rc<T> {
        match self {
            Self::Owned(value) => Rc::new(value),
            Self::Shared(value) => value,
        }
    }
}

enum Stored<T> {
    Unset,
    Explicit(PropertyValue<T>),
    Cached(PropertyValue<T>),
}

// Use the unused pointer slot of an absent supplier for the comparator.
// Adding a separate enum variant would grow every ordinary property.
enum Binding<T> {
    Local(Option<fn(&T, &T) -> bool>),
    Supplied(Box<dyn Fn() -> T>),
}

/// Stores an explicit value or a lazily computed binding result.
///
/// The default closure supplied to `get` describes the same binding on each read.
pub struct Property<T> {
    describe: Option<fn(&T) -> Option<String>>,
    value: RefCell<Stored<T>>,
    binding: Binding<T>,
    dependency: Rc<DependencyNode>,
}

impl<T> Default for Property<T> {
    fn default() -> Self {
        Self::new(None)
    }
}

impl<T> Property<T> {
    pub fn new(binding: Option<Box<dyn Fn() -> T>>) -> Self {
        Self {
            describe: None,
            value: RefCell::new(Stored::Unset),
            binding: binding.map_or(Binding::Local(None), Binding::Supplied),
            dependency: Rc::default(),
        }
    }

    /// Share the refresh trampoline across generated getters of the same type.
    #[doc(hidden)]
    pub fn formula_for<S: 'static>(
        owner: &Weak<S>,
        read: fn(Rc<S>) -> T,
        same: fn(&T, &T) -> bool,
    ) -> Self
    where
        T: 'static,
    {
        let owner = owner.clone();
        Self::formula(same, move || {
            if let Some(state) = owner.upgrade() {
                let _ = read(state);
            }
        })
    }

    /// A lazy, pure formula. The refresh callback must use a weak owner and
    /// read this same property. It only runs when a downstream cache is read.
    /// Computed results compare equal using the same rules as explicit writes.
    pub fn formula(same: fn(&T, &T) -> bool, refresh: impl Fn() + 'static) -> Self {
        let mut node = DependencyNode::default();
        node.formula = true;
        node.dependents
            .replace(Dependents::Formula(Box::new(Formula {
                links: Vec::new(),
                refresh: Rc::new(refresh),
            })));
        Self {
            describe: None,
            value: RefCell::new(Stored::Unset),
            binding: Binding::Local(Some(same)),
            dependency: Rc::new(node),
        }
    }

    #[doc(hidden)]
    pub fn traced(
        mut self,
        label: impl Into<std::borrow::Cow<'static, str>>,
        describe: fn(&T) -> Option<String>,
    ) -> Self {
        let _ = self.dependency.label.set(label.into());
        self.describe = Some(describe);
        self
    }

    pub fn set(&self, value: T) {
        self.replace(Stored::Explicit(PropertyValue::Owned(value)), true);
    }

    /// Read a covered stack entry from an immutable snapshot. The stack owns
    /// this property and disallows navigation during the operation. Keep the
    /// committed dependency graph and cached values intact, even on error.
    pub(crate) fn with_projected_value<R>(&self, value: T, run: impl FnOnce() -> R) -> R {
        struct Restore<'a, T>(&'a Property<T>, Stored<T>);
        impl<T> Drop for Restore<'_, T> {
            fn drop(&mut self) {
                self.0
                    .value
                    .replace(std::mem::replace(&mut self.1, Stored::Unset));
                EVALUATING.with(|context| {
                    context.borrow_mut().projections.pop();
                });
            }
        }
        let mut affected = HashMap::new();
        let mut pending = Vec::new();
        self.dependency.push_dependents(|n| pending.push(n), false);
        while let Some(node) = pending.pop() {
            if affected
                .insert(Rc::as_ptr(&node), Rc::downgrade(&node))
                .is_none()
            {
                node.push_dependents(|n| pending.push(n), false);
            }
        }
        EVALUATING.with(|context| context.borrow_mut().projections.push(affected));
        let stored = self
            .value
            .replace(Stored::Explicit(PropertyValue::Owned(value)));
        let _restore = Restore(self, stored);
        run()
    }

    /// Inspect whether a cached binding needs reevaluation without tracking a read.
    pub fn is_dirty(&self) -> bool {
        if self.dependency.pending.get() {
            self.dependency.validate(0, false);
        }
        self.dependency.dirty.get()
    }

    /// A row is synchronized before rendering. The field reader tracks
    /// its own signal, so it must not subscribe to the complete record.
    pub(crate) fn read_row_value<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        let value = self.value.borrow();
        let Stored::Explicit(current) = &*value else {
            unreachable!("row input has not been initialized")
        };
        read(current.value())
    }

    /// Inspect the current explicit or clean cached value without evaluating a binding.
    pub(crate) fn matches_current(&self, predicate: impl FnOnce(&T) -> bool) -> bool {
        match &*self.value.borrow() {
            Stored::Explicit(value) => predicate(value.value()),
            Stored::Cached(value) if !self.dependency.dirty.get() => predicate(value.value()),
            _ => false,
        }
    }

    pub fn reset(&self) {
        if matches!(*self.value.borrow(), Stored::Explicit(_)) {
            self.replace(Stored::Unset, true);
        }
    }

    fn replace(&self, value: Stored<T>, changed: bool) {
        if changed
            && let (Some(name), Some(describe)) = (self.dependency.label.get(), self.describe)
        {
            crate::update_profile::change(name, || {
                let scalar = |stored: &Stored<T>| match stored {
                    Stored::Explicit(v) => describe(v.value()),
                    Stored::Cached(v) if !self.dependency.dirty.get() => describe(v.value()),
                    _ => None,
                };
                (scalar(&self.value.borrow()), scalar(&value))
            });
        }
        let previous = self.value.replace(value);
        self.dependency.detach();
        self.dependency.pending.set(false);
        self.dependency.dirty.set(true);
        if changed {
            self.dependency.notify();
        }
        drop(previous);
    }
    #[doc(hidden)]
    pub fn set_if_changed_by(&self, value: T, equal: impl FnOnce(&T, &T) -> bool) {
        let changed = match &*self.value.borrow() {
            Stored::Explicit(current) => {
                if equal(current.value(), &value) {
                    return;
                }
                true
            }
            Stored::Cached(current) if !self.dependency.dirty.get() => {
                !equal(current.value(), &value)
            }
            Stored::Unset | Stored::Cached(_) => true,
        };
        self.replace(Stored::Explicit(PropertyValue::Owned(value)), changed);
    }
}

impl<T: PartialEq> Property<T> {
    /// Override the binding and invalidate dependents only when its known value changes.
    pub fn set_if_changed(&self, value: T) {
        self.set_if_changed_by(value, T::eq);
    }
}

impl<T: Clone> Property<T> {
    /// Return an explicit or clean cached value without evaluating or tracking the binding.
    #[doc(hidden)]
    pub fn cached_value(&self) -> Option<T> {
        match &*self.value.borrow() {
            Stored::Explicit(value) => Some(value.value().clone()),
            Stored::Cached(value) if !self.dependency.dirty.get() => Some(value.value().clone()),
            _ => None,
        }
    }

    /// Observe an explicit override while leaving the default to the caller.
    pub fn explicit_value(&self) -> Option<T> {
        self.dependency.track();
        match &*self.value.borrow() {
            Stored::Explicit(value) => {
                if let Some(name) = self.dependency.label.get() {
                    crate::update_profile::read(name, "read");
                }
                Some(value.value().clone())
            }
            _ => None,
        }
    }

    pub fn get(&self, default: impl FnOnce() -> T) -> T {
        self.try_get(|| Ok::<_, std::convert::Infallible>(default()))
            .unwrap_or_else(|error| match error {})
    }

    /// Store the initialization result as a value, detaching its dependencies.
    #[doc(hidden)]
    pub fn get_once(&self, initialize: impl FnOnce() -> T) -> T {
        self.try_get_once(|| Ok::<_, std::convert::Infallible>(initialize()))
            .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn try_get_once<E>(&self, initialize: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        if let Some(value) = self.cached_value() {
            self.dependency.track();
            if let Some(name) = self.dependency.label.get() {
                crate::update_profile::read(name, "read");
            }
            return Ok(value);
        }
        let value = self.try_get(initialize)?;
        // A snapshot is the stored initial value. Keep it distinct from a later
        // write so reload can use a revised initializer for untouched storage.
        self.replace(Stored::Cached(PropertyValue::Owned(value.clone())), false);
        self.dependency.dirty.set(false);
        Ok(value)
    }

    /// Evaluate a binding without caching a failed result.
    #[doc(hidden)]
    pub fn try_get<E>(&self, default: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        self.try_get_with(true, || match &self.binding {
            Binding::Supplied(binding) => Ok(binding()),
            _ => default(),
        })
    }

    /// Get an immutable value handle without cloning its payload. Shared
    /// handles retain the previous value when the property is updated.
    #[doc(hidden)]
    pub fn get_shared(&self, default: impl FnOnce() -> T) -> Rc<T> {
        self.try_get_shared(|| Ok::<_, std::convert::Infallible>(default()))
            .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn try_get_shared<E>(&self, default: impl FnOnce() -> Result<T, E>) -> Result<Rc<T>, E> {
        assert!(
            !self.dependency.evaluating.get(),
            "cyclic property evaluation"
        );
        let mode = self.dependency.track();
        if mode == ReadMode::Normal && self.dependency.pending.get() {
            self.dependency.validate(0, true);
        }
        if (mode != ReadMode::Projected || matches!(*self.value.borrow(), Stored::Explicit(_)))
            && let Some(value) = self.share_current()
        {
            crate::update_profile::property(false);
            if let Some(name) = self.dependency.label.get() {
                crate::update_profile::read(name, "hit");
            }
            return Ok(value);
        }
        let read = || match &self.binding {
            Binding::Supplied(binding) => Ok(binding()),
            _ => default(),
        };
        if mode != ReadMode::Normal {
            return self.read_projected(read).map(Rc::new);
        }
        let value = Rc::new(self.evaluate_binding(read)?);
        if !self.dependency.dirty.get() {
            self.value
                .replace(Stored::Cached(PropertyValue::Shared(value.clone())));
        }
        Ok(value)
    }

    fn share_current(&self) -> Option<Rc<T>> {
        let mut stored = self.value.borrow_mut();
        match &*stored {
            Stored::Unset => return None,
            Stored::Cached(_) if self.dependency.dirty.get() => return None,
            Stored::Explicit(PropertyValue::Shared(value))
            | Stored::Cached(PropertyValue::Shared(value)) => return Some(value.clone()),
            _ => {}
        }
        let (explicit, value) = match std::mem::replace(&mut *stored, Stored::Unset) {
            Stored::Explicit(value) => (true, value.into_shared()),
            Stored::Cached(value) => (false, value.into_shared()),
            Stored::Unset => return None,
        };
        let shared = PropertyValue::Shared(value.clone());
        *stored = if explicit {
            Stored::Explicit(shared)
        } else {
            Stored::Cached(shared)
        };
        Some(value)
    }

    /// Validate a by-value snapshot without making its consumer depend
    /// on the lifetime of this cache. The cache still tracks its own inputs.
    pub(crate) fn get_untracked(&self, default: impl FnOnce() -> T) -> T {
        self.try_get_with(false, || {
            Ok::<_, std::convert::Infallible>(match &self.binding {
                Binding::Supplied(binding) => binding(),
                _ => default(),
            })
        })
        .unwrap_or_else(|error| match error {})
    }

    fn try_get_with<E>(&self, track: bool, read: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        assert!(
            !self.dependency.evaluating.get(),
            "cyclic property evaluation"
        );
        let mode = if track {
            self.dependency.track()
        } else {
            ReadMode::Normal
        };
        if mode == ReadMode::Normal && self.dependency.pending.get() {
            self.dependency.validate(0, true);
        }
        match &*self.value.borrow() {
            Stored::Explicit(value) => {
                if let Some(name) = self.dependency.label.get() {
                    crate::update_profile::read(name, "read");
                }
                return Ok(value.value().clone());
            }
            Stored::Cached(value)
                if mode != ReadMode::Projected && !self.dependency.dirty.get() =>
            {
                crate::update_profile::property(false);
                if let Some(name) = self.dependency.label.get() {
                    crate::update_profile::read(name, "hit");
                }
                return Ok(value.value().clone());
            }
            Stored::Unset | Stored::Cached(_) => {}
        }

        if mode != ReadMode::Normal {
            return self.read_projected(read);
        }
        let value = self.evaluate_binding(read)?;
        if !self.dependency.dirty.get() {
            let cached = value.clone();
            if !self.dependency.dirty.get() {
                self.value
                    .replace(Stored::Cached(PropertyValue::Owned(cached)));
            }
        }
        Ok(value)
    }

    fn read_projected<E>(&self, read: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        // Track reads in the outer render, without caching projected results
        // or replacing the original binding's dependencies.
        struct Reset<'a>(&'a Cell<bool>);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        self.dependency.evaluating.set(true);
        let _reset = Reset(&self.dependency.evaluating);
        read()
    }

    fn evaluate_binding<E>(&self, read: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        crate::update_profile::property(true);
        if let Some(name) = self.dependency.label.get() {
            crate::update_profile::read(name, "evaluate");
        }
        let value = self.dependency.evaluate(read).inspect_err(|_| {
            if !self.dependency.dirty.replace(true) {
                self.dependency.notify();
            }
        })?;
        if let Binding::Local(Some(same)) = self.binding {
            let changed = match &*self.value.borrow() {
                Stored::Cached(old) => !same(old.value(), &value),
                _ => false,
            };
            if changed || self.dependency.dirty.get() {
                self.dependency.propagate(true);
            }
        }
        Ok(value)
    }
}

impl<T: Clone, E: Clone> Property<Result<T, E>> {
    fn get_result(&self, default: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        self.try_get_with(true, || {
            match &self.binding {
                Binding::Supplied(binding) => binding(),
                _ => default(),
            }
            .map(Ok)
        })?
    }
}

/// Storage for a generated component input. Linked inputs track the actual
/// source property and forward writes without allocating a second value slot.
#[doc(hidden)]
pub enum InputProperty<T> {
    Local(Property<T>),
    ReadOnly(Box<Self>),
    Initial {
        value: Property<T>,
        read: Box<dyn Fn() -> Option<T>>,
    },
    Linked {
        read: Box<dyn Fn() -> Option<T>>,
        write: Box<dyn Fn(T)>,
    },
    State {
        value: Property<T>,
        read: Box<dyn Fn() -> Option<T>>,
        base: Box<Self>,
    },
}

impl<T> Default for InputProperty<T> {
    fn default() -> Self {
        Self::Local(Property::default())
    }
}

impl<T> InputProperty<T> {
    #[doc(hidden)]
    pub fn traced(self, label: &'static str, describe: fn(&T) -> Option<String>) -> Self {
        match self {
            Self::Local(value) => Self::Local(value.traced(label, describe)),
            other => other,
        }
    }

    pub fn bound(read: impl Fn() -> T + 'static) -> Self {
        Self::Local(Property::new(Some(Box::new(read))))
    }

    /// Evaluate a supplied binding while it is available, then use the
    /// component's own property default.
    #[doc(hidden)]
    pub fn bound_optional(read: impl Fn() -> Option<T> + 'static) -> Self {
        Self::default().with_state(read)
    }

    /// Supply a value at construction without retaining the caller's binding.
    #[doc(hidden)]
    pub fn initial_optional(read: impl Fn() -> Option<T> + 'static) -> Self {
        Self::Initial {
            value: Property::default(),
            read: Box::new(read),
        }
    }

    pub fn linked(read: impl Fn() -> Option<T> + 'static, write: impl Fn(T) + 'static) -> Self {
        Self::Linked {
            read: Box::new(read),
            write: Box::new(write),
        }
    }

    /// Preserve a supplied binding when the receiving component tries to write.
    #[doc(hidden)]
    pub fn protect_binding(self) -> Self {
        match self {
            Self::State { .. } => Self::ReadOnly(Box::new(self)),
            Self::Local(property) if matches!(property.binding, Binding::Supplied(_)) => {
                Self::ReadOnly(Box::new(Self::Local(property)))
            }
            _ => self,
        }
    }

    #[doc(hidden)]
    pub fn is_writable(&self) -> bool {
        !matches!(self, Self::ReadOnly(_))
    }

    /// Add a lazy state binding above an existing input. An explicit write
    /// replaces this binding until reset, including when the value is equal.
    pub fn with_state(self, read: impl Fn() -> Option<T> + 'static) -> Self {
        let protected = !self.is_writable();
        let state = Self::State {
            value: Property::default(),
            read: Box::new(read),
            base: Box::new(self),
        };
        if protected {
            state.protect_binding()
        } else {
            state
        }
    }

    pub fn reset(&self) {
        match self {
            Self::Local(value) | Self::State { value, .. } => value.reset(),
            Self::Initial { .. } | Self::Linked { .. } | Self::ReadOnly(_) => {}
        }
    }

    #[doc(hidden)]
    pub fn set_if_changed_by(&self, value: T, equal: impl FnOnce(&T, &T) -> bool) {
        match self {
            Self::Local(property)
            | Self::Initial {
                value: property, ..
            }
            | Self::State {
                value: property, ..
            } => property.set_if_changed_by(value, equal),
            Self::Linked { write, .. } => write(value),
            Self::ReadOnly(_) => {}
        }
    }
}

impl<T: Clone> InputProperty<T> {
    /// Evaluate connected initializers after the owning component graph exists.
    #[doc(hidden)]
    pub fn freeze_initial(&self) {
        match self {
            Self::Initial { value, read } if value.cached_value().is_none() => {
                if let Some(initial) = read() {
                    value.get_once(|| initial);
                }
            }
            Self::State { base, .. } | Self::ReadOnly(base) => base.freeze_initial(),
            _ => {}
        }
    }

    #[doc(hidden)]
    pub fn get_shared(&self, default: impl FnOnce() -> T) -> Rc<T> {
        match self {
            Self::Local(property) => property.get_shared(default),
            Self::ReadOnly(base) => base.get_shared(default),
            Self::Linked { read, .. } => Rc::new(read().unwrap_or_else(default)),
            Self::Initial { value, read } => {
                Rc::new(value.get_once(|| read().unwrap_or_else(default)))
            }
            Self::State { value, read, base } => {
                value.get_shared(|| read().unwrap_or_else(|| base.get(default)))
            }
        }
    }

    pub fn get(&self, default: impl FnOnce() -> T) -> T {
        match self {
            Self::Local(property) => property.get(default),
            Self::ReadOnly(base) => base.get(default),
            Self::Linked { read, .. } => read().unwrap_or_else(default),
            Self::Initial { value, read } => value.get_once(|| read().unwrap_or_else(default)),
            Self::State { value, read, base } => {
                value.get(|| read().unwrap_or_else(|| base.get(default)))
            }
        }
    }
}

impl<T: Clone, E: Clone> InputProperty<Result<T, E>> {
    #[doc(hidden)]
    pub fn freeze_initial_result(&self) -> Result<(), E> {
        match self {
            Self::Initial { value, read } if value.cached_value().is_none() => {
                if let Some(initial) = read() {
                    let initial = initial?;
                    let _ = value.get_once(|| Ok(initial));
                }
            }
            Self::State { base, .. } | Self::ReadOnly(base) => base.freeze_initial_result()?,
            _ => {}
        }
        Ok(())
    }

    /// A failed input read leaves the binding dirty so it can be retried.
    #[doc(hidden)]
    pub fn get_result(&self, default: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        match self {
            Self::Local(property) => property.get_result(default),
            Self::ReadOnly(base) => base.get_result(default),
            Self::Linked { read, .. } => read().unwrap_or_else(default),
            Self::Initial { value, read } => {
                value.try_get_once(|| read().unwrap_or_else(default).map(Ok))?
            }
            Self::State { value, read, base } => {
                value.get_result(|| read().unwrap_or_else(|| base.get_result(default)))
            }
        }
    }
}

impl<T: PartialEq> InputProperty<T> {
    pub fn set_if_changed(&self, value: T) {
        self.set_if_changed_by(value, T::eq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Meter {
        input: Property<i64>,
        select: Property<bool>,
        backup: Property<i64>,
        bucket: Property<i64>,
        positive: Property<bool>,
        probes: Cell<usize>,
    }
    impl Meter {
        fn new() -> Rc<Self> {
            Rc::new_cyclic(|owner: &Weak<Self>| {
                let weak = owner.clone();
                let other = owner.clone();
                Self {
                    input: Property::default(),
                    select: Property::default(),
                    backup: Property::default(),
                    bucket: Property::formula(i64::eq, move || {
                        if let Some(meter) = weak.upgrade() {
                            meter.bucket();
                        }
                    }),
                    positive: Property::formula(bool::eq, move || {
                        if let Some(meter) = other.upgrade() {
                            meter.positive();
                        }
                    }),
                    probes: Cell::new(0),
                }
            })
        }
        fn bucket(&self) -> i64 {
            self.bucket.get(|| {
                self.probes.set(self.probes.get() + 1);
                if self.select.get(|| true) {
                    self.input.get(|| 1) / 10
                } else {
                    self.backup.get(|| 1) / 10
                }
            })
        }
        fn positive(&self) -> bool {
            self.positive.get(|| self.bucket() > 0)
        }
    }

    #[test]
    fn equal_formulas_keep_consumers_clean_through_diamonds_and_direct_reads() {
        let m = Meter::new();
        let calls = Cell::new(0);
        let result = Property::default();
        let read = || {
            result.get(|| {
                calls.set(calls.get() + 1);
                (m.positive(), m.bucket())
            })
        };
        assert_eq!(read(), (false, 0));
        m.input.set(21);
        m.input.set(2);
        assert_eq!(m.probes.get(), 1);
        assert_eq!(read(), (false, 0));
        assert_eq!((m.probes.get(), calls.get()), (2, 1));
        m.input.set(15);
        assert_eq!(m.bucket(), 1);
        assert_eq!(read(), (true, 1));
        assert_eq!(calls.get(), 2);
        m.input.set(17);
        assert_eq!(m.bucket(), 1);
        assert_eq!(read(), (true, 1));
        assert_eq!(calls.get(), 2);
        m.input.set(22);
        assert_eq!(read(), (true, 2));
        assert_eq!(calls.get(), 3);
        assert!(!result.is_dirty());
    }

    #[test]
    fn equal_results_still_reconcile_sources_and_unconditional_writes_win() {
        let m = Meter::new();
        let calls = Cell::new(0);
        let outside = Property::default();
        let result = Property::default();
        let read = || {
            result.get_shared(|| {
                calls.set(calls.get() + 1);
                (m.positive(), outside.get(|| 1))
            })
        };
        let old = read();
        m.select.set(false);
        assert!(Rc::ptr_eq(&old, &read()));
        m.input.set(20);
        assert!(!result.is_dirty());
        m.backup.set(12);
        assert_eq!(*read(), (true, 1));
        m.backup.set(24);
        assert_eq!(*read(), (true, 1));
        assert_eq!(calls.get(), 2);
        m.backup.set(25);
        outside.set(2);
        assert_eq!(*read(), (true, 2));
        outside.set(3);
        m.backup.set(27);
        assert_eq!(*read(), (true, 3));
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn resolving_a_changed_formula_does_not_reinvalidate_an_active_ancestor() {
        for fanout in [false, true] {
            let m = Meter::new();
            let direct = Property::default();
            let middle = Property::default();
            let sibling = Property::default();
            let outer = Property::default();
            let read = || outer.get_shared(|| (direct.get(|| 0), middle.get(|| m.bucket())));
            assert_eq!(*read(), (0, 0));
            if fanout {
                assert_eq!(sibling.get(|| m.bucket() + 1), 1);
            }
            m.input.set(21);
            direct.set(1);
            // The direct edit makes outer evaluate before middle resolves
            // its pending formula. That resolution is part of this read.
            let current = read();
            assert_eq!(*current, (1, 2));
            assert!(!outer.is_dirty(), "fanout={fanout}");
            assert!(Rc::ptr_eq(&current, &read()));
            if fanout {
                assert_eq!(sibling.get(|| m.bucket() + 1), 3);
            }
        }
    }

    #[test]
    fn a_new_write_during_an_ancestor_read_still_invalidates_the_result() {
        let m = Meter::new();
        let middle = Property::default();
        let outer = Property::default();
        let read = || middle.get(|| m.bucket());
        let observed = outer.get(|| {
            let old = read();
            m.input.set(31);
            old
        });
        assert_eq!(observed, 0);
        assert!(outer.is_dirty());
        assert_eq!(outer.get(read), 3);
        assert!(!outer.is_dirty());
    }

    #[test]
    fn inspecting_dirty_inputs_never_runs_formula_code_or_loses_watches() {
        let m = Meter::new();
        let result = Property::default();
        let outside = Property::default();
        let read = || result.get(|| (m.bucket(), outside.get(|| 4)));
        let tracker = PropertyTracker::new(|| {});
        assert_eq!(tracker.evaluate(read), (0, 4));
        m.input.set(7);
        assert!(tracker.is_dirty() && result.is_dirty());
        assert_eq!(m.probes.get(), 1);
        watch_reads(|watch| {
            assert_eq!(read(), (0, 4));
            assert!(!tracker.is_dirty());
            assert!(!watch.changed());
            outside.set(5);
            assert!(watch.changed());
        });
        assert!(tracker.is_dirty());
        assert_eq!(read(), (0, 5));
    }

    #[test]
    fn projected_and_failed_formulas_cannot_commit_speculative_values() {
        let m = Meter::new();
        let result = Property::default();
        let read = || result.get(|| m.positive());
        assert!(!read());
        m.input.set(3);
        assert!(m.input.with_projected_value(22, read));
        assert!(!read());
        assert!(!result.is_dirty());
        let trigger = Property::default();
        let broken = Property::formula(i64::eq, || {});
        let consumer = Property::default();
        let get = || {
            consumer.try_get(|| {
                broken.try_get(|| match trigger.get(|| 1) {
                    0 => Err("failure"),
                    v => Ok(v),
                })
            })
        };
        assert_eq!(get(), Ok(1));
        trigger.set(0);
        assert_eq!(get(), Err("failure"));
        trigger.set(5);
        assert_eq!(get(), Ok(5));
    }

    #[test]
    fn component_services_are_lazy_unique_and_dropped_with_the_owner() {
        let service = ComponentService::<Rc<Cell<u32>>>::default();
        assert!(service.0.get().is_none());
        service.get().set(42);
        let weak = Rc::downgrade(service.get());
        assert_eq!(service.get().get(), 42);
        assert_eq!(weak.strong_count(), 1);
        drop(service);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn host_tracker_coalesces_and_replaces_dependencies_without_enlarging_links() {
        assert_eq!(
            size_of::<Binding<i64>>(),
            size_of::<Option<Box<dyn Fn() -> i64>>>()
        );
        assert_eq!(
            size_of::<RefCell<Dependents>>(),
            size_of::<RefCell<Vec<Weak<DependencyNode>>>>()
        );
        let left = Property::default();
        let right = Property::default();
        let choose_left = Property::default();
        let computed = Property::default();
        let read = || {
            computed.get(|| {
                if choose_left.get(|| true) {
                    left.get(|| 1)
                } else {
                    right.get(|| 2)
                }
            })
        };
        let wakes = Rc::new(Cell::new(0));
        let posted = wakes.clone();
        let tracker = PropertyTracker::new(move || posted.set(posted.get() + 1));
        assert!(tracker.is_dirty());
        assert_eq!(tracker.evaluate(read), 1);
        assert!(!tracker.is_dirty());
        left.with_projected_value(8, || assert_eq!(read(), 8));
        right.set(3);
        assert_eq!(wakes.get(), 0);
        left.set(4);
        left.set(5);
        choose_left.set(false);
        assert_eq!(wakes.get(), 1);
        assert_eq!(tracker.evaluate(read), 3);
        left.set(6);
        assert!(!tracker.is_dirty());
        right.set(7);
        assert_eq!(wakes.get(), 2);
        assert_eq!(tracker.evaluate(read), 7);
        drop(tracker);
        right.set(8);
        assert_eq!(wakes.get(), 2);
    }

    #[test]
    fn large_bindings_deduplicate_reads_and_detach_unused_inputs() {
        let wide = Property::default();
        wide.set(true);
        let inputs: Vec<Property<i32>> = (0..128).map(|_| Property::default()).collect();
        let total = Property::default();
        let sum = || {
            if wide.get(|| false) {
                inputs
                    .iter()
                    .map(|input| input.get(|| 1) + input.get(|| 1))
                    .sum()
            } else {
                inputs[0].get(|| 1)
            }
        };

        assert_eq!(total.get(sum), 256);
        {
            let dependencies = total.dependency.sources.borrow();
            assert_eq!(dependencies.nodes.len(), 129);
            assert_eq!(dependencies.index.as_ref().unwrap().slots.len(), 129);
        }
        inputs[127].set(7);
        assert!(total.is_dirty());
        assert_eq!(total.get(sum), 268);

        wide.set(false);
        assert_eq!(total.get(sum), 1);
        assert!(total.dependency.sources.borrow().index.is_none());
        inputs[127].set(9);
        assert!(!total.is_dirty());
        inputs[0].set(4);
        assert!(total.is_dirty());
        assert_eq!(total.get(sum), 4);
    }

    #[test]
    fn bindings_reconcile_reordered_reads_and_ignore_unread_writes() {
        for count in [4_i64, 256] {
            let inputs = (0..count)
                .map(|value| {
                    let input = Property::default();
                    input.set(value);
                    input
                })
                .collect::<Vec<_>>();
            let use_even = Property::default();
            let change_after_read = Cell::new(false);
            let result = Property::<i64>::default();
            let evaluate = || {
                if !use_even.get(|| false) {
                    return inputs.iter().map(|input| input.get(|| 0)).sum();
                }
                // This source participated in the previous evaluation only.
                inputs[1].set(999);
                (0..inputs.len())
                    .step_by(2)
                    .rev()
                    .map(|index| {
                        let value = inputs[index].get(|| 0);
                        if index == 0 && change_after_read.replace(false) {
                            inputs[index].set(value + 1);
                        }
                        value
                    })
                    .sum()
            };
            assert_eq!(result.get(evaluate), (0..count).sum::<i64>());
            use_even.set(true);
            let even: i64 = (0..count).step_by(2).sum();
            assert_eq!(result.get(evaluate), even);
            assert!(!result.is_dirty());
            inputs[1].set(500);
            assert!(!result.is_dirty());

            inputs[2].set(22);
            assert!(result.is_dirty());
            change_after_read.set(true);
            assert_eq!(result.get(evaluate), even + 20);
            assert!(result.is_dirty());
            assert_eq!(result.get(evaluate), even + 21);
            assert!(!result.is_dirty());
        }
    }

    #[test]
    fn failed_evaluation_unlinks_inputs_that_were_not_read() {
        for count in [4, 128] {
            let inputs = (0..count)
                .map(|_| ChangeSignal::default())
                .collect::<Vec<_>>();
            let result = Property::<i64>::default();
            assert_eq!(
                result.get(|| {
                    for input in &inputs {
                        input.track();
                    }
                    1
                }),
                1,
            );
            inputs[0].notify();
            let rejected = result.try_get(|| {
                inputs[0].track();
                Err("interrupted binding")
            });
            assert_eq!(rejected, Err("interrupted binding"));
            assert!(result.is_dirty());
            assert!(inputs[0].has_observers());
            assert!(!inputs[1].has_observers());
            assert!(result.dependency.sources.borrow().index.is_none());
            assert_eq!(result.get(|| 2), 2);
        }
    }

    #[test]
    fn indexed_binding_observes_new_inputs_after_a_branch_switch() {
        let previous = (0..128)
            .map(|_| ChangeSignal::default())
            .collect::<Vec<_>>();
        let current = (0..128)
            .map(|_| ChangeSignal::default())
            .collect::<Vec<_>>();
        let switched = Property::default();
        let result = Property::<bool>::default();
        let evaluate = || {
            let switched = switched.get(|| false);
            for input in if switched { &current } else { &previous } {
                input.track();
            }
            switched
        };
        assert!(!result.get(evaluate));
        switched.set(true);
        assert!(result.get(evaluate));
        assert!(!previous[0].has_observers());
        previous[127].notify();
        assert!(!result.is_dirty());
        current[127].notify();
        assert!(result.is_dirty());
        assert!(result.get(evaluate));
        switched.set(false);
        assert!(!result.get(evaluate));
        assert!(!current[127].has_observers());
    }

    #[test]
    fn shared_string_reads_reuse_the_cached_buffer_until_invalidated() {
        let input = Property::default();
        let binding = Property::default();
        input.set("first value".to_string());
        let first = binding.get_shared(|| input.get(String::new));
        let same = binding.get_shared(|| panic!("shared value was already computed"));
        assert!(Rc::ptr_eq(&first, &same));
        assert_eq!(binding.get(String::new), "first value");

        input.set("second value".to_string());
        assert!(binding.is_dirty());
        let second = binding.get_shared(|| input.get(String::new));
        assert!(!Rc::ptr_eq(&first, &second));
        assert_eq!(first.as_str(), "first value");
        assert_eq!(second.as_str(), "second value");
    }

    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn read_watch_keeps_live_inputs_of_a_dropped_cached_binding() {
        let input = Rc::new(Property::default());
        input.set(1);
        let sampled = Property::new(Some(Box::new({
            let input = input.clone();
            move || input.get(|| 0)
        })));
        assert_eq!(sampled.get(|| 0), 1);

        watch_reads(|reads| {
            assert_eq!(sampled.get(|| 0), 1);
            drop(sampled);
            assert!(!reads.changed());
            input.set(2);
            assert!(reads.changed());
        });
    }

    #[test]
    fn state_input_restores_the_live_fallback_after_reset() {
        let active = Rc::new(Property::default());
        active.set(true);
        let base = Property::default();
        base.set(1);
        let state = active.clone();
        let input = InputProperty::default().with_state(move || state.get(|| false).then_some(2));
        let read = || input.get(|| base.get(|| 0));

        assert_eq!(read(), 2);
        input.set_if_changed(2);
        active.set(false);
        base.set(3);
        assert_eq!(read(), 2);
        input.reset();
        assert_eq!(read(), 3);
        active.set(true);
        assert_eq!(read(), 2);
    }

    #[test]
    fn invalidation_reaches_a_diamond_once() {
        let source = Property::default();
        let left = Property::default();
        let right = Property::default();
        let total = Property::default();
        let evaluations = Cell::new(0);

        source.set(1);
        let value = || {
            total.get(|| {
                evaluations.set(evaluations.get() + 1);
                let left = left.get(|| source.get(|| 0) + source.get(|| 0));
                left + right.get(|| source.get(|| 0) * 3)
            })
        };
        assert_eq!(value(), 5);
        source.set(2);
        source.set(3);
        assert_eq!(evaluations.get(), 1);
        assert_eq!(value(), 15);
        assert_eq!(value(), 15);
        assert_eq!(evaluations.get(), 2);
    }

    #[test]
    fn unwinding_a_nested_evaluation_allows_retry_and_restores_tracking() {
        let source = Property::default();
        let inner = Property::default();
        let outer = Property::default();
        let first = Cell::new(true);
        source.set(7);

        let value = || {
            outer.get(|| {
                catch_unwind(AssertUnwindSafe(|| {
                    inner.get(|| {
                        let number = source.get(|| 0);
                        assert!(!first.replace(false), "transient failure");
                        number
                    })
                }))
                .unwrap_or(0)
            })
        };
        assert_eq!(value(), 0);
        assert_eq!(value(), 7);
        source.set(9);
        assert_eq!(value(), 9);
    }

    #[test]
    fn invalidation_during_evaluation_does_not_cache_an_obsolete_result() {
        let source = Property::default();
        let derived = Property::default();
        source.set(1);

        assert_eq!(
            derived.get(|| {
                let previous = source.get(|| 0);
                source.set(2);
                previous
            }),
            1
        );
        assert_eq!(derived.get(|| source.get(|| 0)), 2);
        assert_eq!(derived.get(|| panic!("cache should be valid")), 2);
    }

    #[test]
    fn dropping_a_source_invalidates_bindings_that_read_through_weak_references() {
        let source = Rc::new(Property::default());
        source.set(8);
        let weak = Rc::downgrade(&source);
        let derived = Property::default();
        let value = || derived.get(|| weak.upgrade().map_or(0, |source| source.get(|| 0)));
        assert_eq!(value(), 8);
        drop(source);
        assert_eq!(value(), 0);
    }
}
