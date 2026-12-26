//! Project independent simulations into named viewports of one UI frame.
//! Scene quotas account for logical GPU reservations at batch capacity.
//! Device-wide scratch, render targets and upload pacing stay on Renderer.
use super::{Extraction, MemoryLimits, RenderWorld, viewport};
use crate::{
    game::{WorldId, WorldSession, WorldSet},
    renderer::{Renderer, gpu_world::WorldReservation},
    runtime::{Component, Node, SceneToken},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneBudget {
    /// Sum of buffer and atlas reservations.
    pub gpu_bytes: u64,
    /// Sub-limit for texture arrays.
    pub atlas_bytes: u64,
}
impl SceneBudget {
    fn limits(self) -> MemoryLimits {
        let mut limits = MemoryLimits {
            gpu_bytes: self.gpu_bytes,
            cpu_bytes: u64::MAX,
            ..Default::default()
        };
        limits.textures.atlas_bytes = self.atlas_bytes;
        limits
    }
}

pub struct SceneReport {
    pub budget: SceneBudget,
    pub reservation: WorldReservation,
    /// A rejected growth keeps the last published projection for this view.
    pub extraction: Result<Extraction, String>,
}

struct View {
    target: String,
    token: SceneToken,
    render: Rc<RefCell<RenderWorld>>,
    budget: SceneBudget,
}
struct Release(Weak<RefCell<RenderWorld>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(render) = self.0.upgrade() {
            render.borrow_mut().clear();
        }
    }
}

pub struct WorldViews {
    total: u64,
    workers: Option<crate::ecs::ComputeBudget>,
    views: BTreeMap<WorldId, View>,
}
impl WorldViews {
    /// Admission reserves the full allowance of each mounted view so one
    /// world growing first cannot starve a sibling. Nothing is allocated here.
    pub fn new(total_gpu_bytes: u64) -> Self {
        Self {
            total: total_gpu_bytes,
            workers: None,
            views: BTreeMap::new(),
        }
    }
    /// Share this budget with WorldSet::advance_parallel to limit nested work.
    pub fn set_workers(&mut self, workers: Option<crate::ecs::ComputeBudget>) {
        self.workers = workers;
    }
    pub fn allocated_budget(&self) -> u64 {
        self.views
            .values()
            .filter(|v| v.token.is_alive())
            .map(|v| v.budget.gpu_bytes)
            .sum()
    }
    pub fn reservation(&self, id: WorldId) -> Option<WorldReservation> {
        let view = self.views.get(&id)?;
        view.token
            .is_alive()
            .then(|| view.render.borrow().reservation())
    }
    fn check(
        &self,
        id: WorldId,
        budget: SceneBudget,
        usage: WorldReservation,
    ) -> Result<(), String> {
        if budget.atlas_bytes > budget.gpu_bytes {
            return Err("Atlas allowance exceeds scene budget".into());
        }
        let other = self
            .views
            .iter()
            .filter(|(k, v)| **k != id && v.token.is_alive())
            .map(|(_, v)| v.budget.gpu_bytes)
            .sum::<u64>();
        if budget.gpu_bytes > self.total.saturating_sub(other) {
            return Err("Combined world budgets exceed view pool".into());
        }
        budget.limits().check(usage)
    }
    pub fn attach<S: WorldSession>(
        &mut self,
        set: &mut WorldSet<S>,
        id: WorldId,
        target: &str,
        render: RenderWorld,
        budget: SceneBudget,
    ) -> Result<(), String> {
        self.views.retain(|_, v| v.token.is_alive());
        if target.is_empty()
            || self.views.contains_key(&id)
            || self.views.values().any(|v| v.target == target)
        {
            return Err("Use a unique mounted world and viewport ID".into());
        }
        let token = set.token(id).map_err(|e| e.to_string())?;
        self.check(id, budget, render.reservation())?;
        let render = Rc::new(RefCell::new(render));
        set.retain(id, Release(Rc::downgrade(&render)))
            .map_err(|e| e.to_string())?;
        self.views.insert(
            id,
            View {
                target: target.to_owned(),
                token,
                render,
                budget,
            },
        );
        Ok(())
    }
    pub fn detach(&mut self, id: WorldId) -> bool {
        self.views.remove(&id).is_some()
    }
    pub fn set_budget(&mut self, id: WorldId, budget: SceneBudget) -> Result<(), String> {
        let usage = self
            .reservation(id)
            .ok_or("World view is no longer mounted")?;
        self.check(id, budget, usage)?;
        self.views.get_mut(&id).ok_or("Missing world view")?.budget = budget;
        Ok(())
    }

    /// Update retained batches for a native window whose authored extension
    /// properties are connected to extensions(). Keep the view manager alive
    /// for as long as the window can draw those registrations.
    pub fn update<S: WorldSession>(
        &mut self,
        set: &WorldSet<S>,
    ) -> Result<BTreeMap<WorldId, SceneReport>, String> {
        self.project(set, None)
    }
    pub fn statistics(
        &self,
        id: WorldId,
    ) -> Vec<(u32, usize, crate::renderer::gpu_world::Statistics)> {
        self.views
            .get(&id)
            .filter(|v| v.token.is_alive())
            .map(|v| v.render.borrow().statistics())
            .unwrap_or_default()
    }
    pub fn extensions(&self, id: WorldId) -> Vec<String> {
        self.views
            .get(&id)
            .filter(|v| v.token.is_alive())
            .map(|v| v.render.borrow().extensions())
            .unwrap_or_default()
    }
    fn project<S: WorldSession>(
        &mut self,
        set: &WorldSet<S>,
        renderer: Option<&Renderer>,
    ) -> Result<BTreeMap<WorldId, SceneReport>, String> {
        self.views.retain(|_, v| v.token.is_alive());
        if self.views.keys().any(|&id| set.get(id).is_none()) {
            return Err("World view belongs to a different set".into());
        }
        let mut views = Vec::new();
        for (&id, view) in &self.views {
            let session = set.get(id).ok_or("Missing mounted world")?;
            let mut render = view.render.borrow_mut();
            if let Some(device) = renderer {
                render.configure_device(device);
            }
            views.push((
                id,
                view.budget,
                render,
                &session.app().world,
                session.clock(),
            ));
        }
        let mut prepared = self
            .workers
            .as_ref()
            .filter(|pool| pool.participants() > 1 && views.len() > 1)
            .map(|pool| {
                let jobs = views
                    .iter()
                    .map(|(_, _, render, w, time)| render.work(w, *time))
                    .collect();
                super::render::parallel::prepare(jobs, pool).into_iter()
            });
        let mut reports = BTreeMap::new();
        for (id, budget, mut render, world, time) in views {
            let extraction = match &mut prepared {
                Some(iter) => iter
                    .next()
                    .ok_or("Missing projection")?
                    .and_then(|output| render.commit(world, time, budget.limits(), output)),
                None => render.extract(world, time, 1., budget.limits()),
            };
            reports.insert(
                id,
                SceneReport {
                    budget,
                    reservation: render.reservation(),
                    extraction,
                },
            );
        }
        Ok(reports)
    }

    /// Compose all views in a fresh copy of the authored UI. Submit once,
    /// without advancing the simulation or changing device-wide limits.
    pub fn frame<S: WorldSession, C: Component + ?Sized, R>(
        &mut self,
        set: &WorldSet<S>,
        renderer: &mut Renderer,
        ui: &C,
        submit: impl FnOnce(&mut Renderer, &Node) -> Result<R, String>,
    ) -> Result<(R, BTreeMap<WorldId, SceneReport>), String> {
        self.views.retain(|_, v| v.token.is_alive());
        let root = ui.render_shared();
        let mut scene = (*root).clone();
        let mut targets = Vec::with_capacity(self.views.len());
        for (&id, view) in &self.views {
            let path = viewport::locate(&root, Some(&view.target))?;
            if root
                .at_path(&path)
                .is_none_or(|v| v.scene_internal_passes_disabled())
            {
                return Err(format!("Viewport {} disables internal passes", view.target));
            }
            targets.push((id, path));
        }
        let reports = self.project(set, Some(renderer))?;
        for (id, path) in targets {
            viewport::bind_at(&mut scene, &path, self.extensions(id))?;
        }
        let result = submit(renderer, &scene);
        for (&id, view) in &self.views {
            view.render.borrow().track_submission(renderer);
            if result.is_ok()
                && reports[&id].extraction.is_ok()
                && let Some(status) = set.status(id)
            {
                status.acknowledge_frame();
            }
        }
        Ok((result?, reports))
    }
}
