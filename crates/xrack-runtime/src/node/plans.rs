//! Compiler proofs and precomputed paths. Installing one must not erase
//! another or evict independently computed snapshot caches.
use super::*;
use crate::PropertyId as Id;
type Key = PropertyKey<'static>;

// A typical declaration supplies at most one slice or vector path. Keep
// that descriptor inline (including the loaded Arc) without allocating.
// Only a combination, such as a grid with reordered children, needs a bundle.
#[derive(Clone, Debug, Default)]
pub(super) enum NodePlans {
    #[default]
    Empty,
    Grid(&'static [GridCellSlot]),
    SharedGrid(Arc<[GridCellSlot]>),
    Order(&'static [usize]),
    SharedOrder(Arc<[usize]>),
    Path(&'static StaticVectorPath),
    LoadedPath(LoadedVectorPath),
    Combined(Rc<PlanBundle>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PlanBundle {
    order: Option<ScenePlanSlice<usize>>,
    grid: Option<ScenePlanSlice<GridCellSlot>>,
    precompiled: Option<&'static StaticVectorPath>,
    loaded: Option<LoadedVectorPath>,
}

impl NodePlans {
    fn grid(&self) -> Option<&[GridCellSlot]> {
        match self {
            Self::Grid(cells) => Some(cells),
            Self::SharedGrid(cells) => Some(cells),
            Self::Combined(plans) => plans.grid.as_deref(),
            _ => None,
        }
    }

    fn order(&self) -> Option<&[usize]> {
        match self {
            Self::Order(order) => Some(order),
            Self::SharedOrder(order) => Some(order),
            Self::Combined(plans) => plans.order.as_deref(),
            _ => None,
        }
    }

    fn precompiled(&self) -> Option<&'static StaticVectorPath> {
        match self {
            Self::Path(path) => Some(path),
            Self::Combined(plans) => plans.precompiled,
            _ => None,
        }
    }

    fn loaded(&self) -> Option<&LoadedVectorPath> {
        match self {
            Self::LoadedPath(path) => Some(path),
            Self::Combined(plans) => plans.loaded.as_ref(),
            _ => None,
        }
    }

    // Promotion is needed only when a second, different plan is installed.
    fn combine(&mut self, add: impl FnOnce(&mut PlanBundle)) {
        let mut plans = PlanBundle::default();
        match std::mem::take(self) {
            Self::Grid(cells) => plans.grid = Some(ScenePlanSlice::Static(cells)),
            Self::SharedGrid(cells) => plans.grid = Some(ScenePlanSlice::Shared(cells)),
            Self::Order(order) => plans.order = Some(ScenePlanSlice::Static(order)),
            Self::SharedOrder(order) => plans.order = Some(ScenePlanSlice::Shared(order)),
            Self::Path(path) => plans.precompiled = Some(path),
            Self::LoadedPath(path) => plans.loaded = Some(path),
            Self::Combined(mut current) => {
                add(Rc::make_mut(&mut current));
                *self = Self::Combined(current);
                return;
            }
            Self::Empty => {}
        }
        add(&mut plans);
        *self = Self::Combined(Rc::new(plans));
    }

    fn clear_order(&mut self) {
        match self {
            Self::Order(_) | Self::SharedOrder(_) => *self = Self::Empty,
            Self::Combined(plans) if plans.order.is_some() => Rc::make_mut(plans).order = None,
            _ => {}
        }
    }
}

impl PartialEq for NodePlans {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::SharedGrid(a), Self::SharedGrid(b)) if Arc::ptr_eq(a, b) => true,
            (Self::SharedOrder(a), Self::SharedOrder(b)) if Arc::ptr_eq(a, b) => true,
            (Self::Combined(a), Self::Combined(b)) if Rc::ptr_eq(a, b) => true,
            _ => {
                self.grid() == other.grid()
                    && self.order() == other.order()
                    && self.precompiled() == other.precompiled()
                    && self.loaded() == other.loaded()
            }
        }
    }
}

impl NodeData {
    pub(super) fn invalidate_child_plans(&mut self) {
        self.natural_order = false;
        match &mut self.plans {
            NodePlans::Empty | NodePlans::Path(_) | NodePlans::LoadedPath(_) => {}
            NodePlans::Combined(plans) if plans.precompiled.is_some() || plans.loaded.is_some() => {
                let plans = Rc::make_mut(plans);
                plans.order = None;
                plans.grid = None;
            }
            _ => self.plans = NodePlans::Empty,
        }
    }
}

impl Node {
    fn plans_mut(&mut self) -> &mut NodePlans {
        &mut self.storage_mut().data.plans
    }

    #[doc(hidden)]
    pub fn set_precompiled_path(&mut self, path: &'static StaticVectorPath) {
        let data = self.plans_mut();
        match data {
            NodePlans::Empty | NodePlans::Path(_) => *data = NodePlans::Path(path),
            _ => data.combine(|plans| plans.precompiled = Some(path)),
        }
    }

    #[doc(hidden)]
    pub fn precompiled_path(&self, commands: &str) -> Option<&'static StaticVectorPath> {
        self.plans
            .precompiled()
            .filter(|path| path.commands == commands)
    }

    #[doc(hidden)]
    pub fn set_loaded_vector_path(&mut self, path: LoadedVectorPath) {
        let data = self.plans_mut();
        match data {
            NodePlans::Empty | NodePlans::LoadedPath(_) => *data = NodePlans::LoadedPath(path),
            _ => data.combine(|plans| plans.loaded = Some(path)),
        }
    }

    #[doc(hidden)]
    pub fn vector_path_geometry(&self, commands: &str) -> Option<([f32; 4], &[VectorSegment])> {
        self.precompiled_path(commands)
            .map(|path| (path.bounds, path.segments))
            .or_else(|| self.plans.loaded()?.geometry(commands))
    }

    #[doc(hidden)]
    pub fn set_static_grid(&mut self, cells: &'static [GridCellSlot]) {
        let data = self.plans_mut();
        match data {
            NodePlans::Empty | NodePlans::Grid(_) | NodePlans::SharedGrid(_) => {
                *data = NodePlans::Grid(cells)
            }
            _ => data.combine(|plans| plans.grid = Some(ScenePlanSlice::Static(cells))),
        }
    }

    #[doc(hidden)]
    pub fn set_shared_grid(&mut self, cells: Arc<[GridCellSlot]>) {
        let data = self.plans_mut();
        match data {
            NodePlans::Empty | NodePlans::Grid(_) | NodePlans::SharedGrid(_) => {
                *data = NodePlans::SharedGrid(cells)
            }
            _ => data.combine(|plans| plans.grid = Some(ScenePlanSlice::Shared(cells))),
        }
    }

    #[doc(hidden)]
    pub fn static_grid(&self) -> Option<&[GridCellSlot]> {
        self.plans.grid()
    }

    #[doc(hidden)]
    pub fn set_static_paint_order(&mut self, order: &'static [usize]) {
        let node = &mut self.storage_mut().data;
        node.natural_order = false;
        if order.is_empty() {
            node.plans.clear_order();
        } else {
            match &mut node.plans {
                NodePlans::Empty | NodePlans::Order(_) | NodePlans::SharedOrder(_) => {
                    node.plans = NodePlans::Order(order)
                }
                data => data.combine(|plans| plans.order = Some(ScenePlanSlice::Static(order))),
            }
        }
    }

    #[doc(hidden)]
    pub fn set_shared_paint_order(&mut self, order: Arc<[usize]>) {
        if order.is_empty() {
            self.set_natural_paint_order();
            return;
        }
        let node = &mut self.storage_mut().data;
        node.natural_order = false;
        match &mut node.plans {
            NodePlans::Empty | NodePlans::Order(_) | NodePlans::SharedOrder(_) => {
                node.plans = NodePlans::SharedOrder(order)
            }
            data => data.combine(|plans| plans.order = Some(ScenePlanSlice::Shared(order))),
        }
    }

    #[doc(hidden)]
    pub fn set_natural_paint_order(&mut self) {
        if !self.natural_order {
            let node = &mut self.storage_mut().data;
            node.natural_order = true;
            node.plans.clear_order();
        }
    }

    #[doc(hidden)]
    pub fn has_natural_paint_order(&self) -> bool {
        self.natural_order
    }

    #[doc(hidden)]
    pub fn set_layout_dependencies(&mut self, plan: Option<LayoutDependencies>) {
        self.storage_mut().snapshot.layout_dependencies = plan;
    }
    pub fn layout_dependencies(&self) -> Option<LayoutDependencies> {
        self.0.snapshot.layout_dependencies
    }
    #[doc(hidden)]
    pub fn set_render_plan(&mut self, plan: Option<RenderPlan>) {
        self.storage_mut().snapshot.render_plan = plan;
    }

    pub fn render_plan(&self) -> Option<RenderPlan> {
        self.0.snapshot.render_plan
    }

    #[doc(hidden)]
    pub fn static_paint_order(&self) -> Option<&[usize]> {
        self.plans.order()
    }

    #[doc(hidden)]
    pub fn paint_order_plan(&self) -> Option<ScenePlanSlice<usize>> {
        match &self.plans {
            NodePlans::Order(order) => Some(ScenePlanSlice::Static(order)),
            NodePlans::SharedOrder(order) => Some(ScenePlanSlice::Shared(order.clone())),
            NodePlans::Combined(plans) => plans.order.clone(),
            _ => None,
        }
    }

    /// Apply a precomputed plan once, including when literals were folded.
    /// Generated code and the interpreter use the same encoding.
    #[doc(hidden)]
    #[inline]
    pub fn apply_update_plan(&mut self, plan: UpdatePlan) {
        let next = self.update_plan.union(plan);
        if next != self.update_plan {
            self.storage_mut().data.update_plan = next;
        }
    }

    #[inline]
    pub(crate) fn shared_update_plan(&self, other: &Self) -> UpdatePlan {
        if self.kind != other.kind {
            return UpdatePlan::NONE;
        }
        self.update_plan.shared(other.update_plan)
    }

    /// For manually constructed nodes, grant only the property's declared rule.
    #[doc(hidden)]
    pub fn mark_paint_only(&mut self, key: impl Into<Key>) {
        if let Some(id) = key.into().id() {
            self.apply_update_plan(UpdatePlan::NONE.with(id.effect(self.kind)));
        }
    }

    #[doc(hidden)]
    pub fn mark_paint_only_background(&mut self) {
        self.mark_paint_only(Id::BACKGROUND);
    }
}
