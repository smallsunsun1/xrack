//! Device-independent feature declarations and their inline recording.
//! The enclosing viewport owns submission, presentation and the color target.
use super::*;
use crate::{SceneExtensionCaptureInput, SceneExtensionPrepare};

#[derive(Default)]
pub(crate) struct FeaturePasses {
    pub graph: FrameGraph,
    colors: Vec<usize>,
    captures: BTreeMap<Resource, SceneExtensionCaptureInput>,
}
impl FeaturePasses {
    pub fn preview(&self, limit: Option<u64>) -> Result<Plan, String> {
        self.validate(&self.captures.values().copied().collect::<Vec<_>>(), limit)
    }
    pub fn capture(
        &mut self,
        name: &str,
        kind: Kind,
        input: SceneExtensionCaptureInput,
    ) -> Result<Resource, String> {
        if !matches!(
            kind,
            Kind::Attachment { samples: 1, .. }
                | Kind::Image {
                    mips: 1,
                    layers: 1,
                    ..
                }
        ) || self.captures.values().any(|v| *v == input)
        {
            return Err("a feature capture requires one unique, single-sample texture".into());
        }
        let id = self.graph.resource(name, kind, true);
        self.captures.insert(id, input);
        Ok(id)
    }
    pub fn draw(&mut self, name: &str, reads: impl IntoIterator<Item = Use>) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let mut uses = Vec::new();
        for u in reads {
            let kind = self.graph.binding_kind(u.resource)?;
            if u.access.writes() || kind == Kind::Token || !seen.insert(u.resource) {
                return Err(format!("expected distinct read-only bindings for {name}"));
            }
            uses.push(u);
        }
        let pass = self.graph.pass(name, Pipe::Graphics, uses, true);
        if let Some(&previous) = self.colors.last() {
            self.graph.depends_on(pass, previous)?;
        }
        self.colors.push(pass);
        Ok(())
    }
    pub fn validate(
        &self,
        declared: &[SceneExtensionCaptureInput],
        limit: Option<u64>,
    ) -> Result<Plan, String> {
        if self.colors.is_empty() {
            return Err("a viewport program requires a color pass".into());
        }
        let mut names = BTreeSet::new();
        for r in &self.graph.resources {
            if r.name.trim().is_empty() || !names.insert(r.name.as_str()) {
                return Err(format!("empty or duplicate feature resource {:?}", r.name));
            }
            if r.exported {
                return Err(
                    "an inline graph returns its result through the viewport color pass".into(),
                );
            }
            if r.imported
                && !self
                    .captures
                    .get(&r.id)
                    .is_some_and(|c| declared.contains(c))
            {
                return Err(format!("unbound viewport import {}", r.name));
            }
        }
        names.clear();
        for (index, task) in self.graph.tasks.iter().enumerate() {
            if task.name.trim().is_empty() || !names.insert(task.name.as_str()) {
                return Err(format!("empty or duplicate feature pass {:?}", task.name));
            }
            if index >= self.colors[0] && self.colors.binary_search(&index).is_err() {
                return Err("feature preparation must precede all viewport color passes".into());
            }
            if task
                .uses
                .iter()
                .any(|u| self.captures.contains_key(&u.resource) && u.access.writes())
            {
                return Err("a declared viewport capture is read-only".into());
            }
            if matches!(&task.program,Some(Program::Transfer(t)) if t.download_size().is_some()) {
                return Err("readbacks require a separately submitted graph".into());
            }
        }
        let plan = self.graph.compile_packed(false, limit)?;
        self.split(&plan)?;
        Ok(plan)
    }
    pub fn split(&self, plan: &Plan) -> Result<usize, String> {
        let start = plan
            .passes
            .len()
            .checked_sub(self.colors.len())
            .ok_or("missing viewport draws")?;
        if plan.passes[start..]
            .iter()
            .map(|p| p.index)
            .ne(self.colors.iter().copied())
        {
            return Err("compiled pass crosses the viewport color boundary".into());
        }
        Ok(start)
    }
    pub fn executor(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        limit: Option<u64>,
    ) -> Result<OverlapArena, String> {
        let lane = ComputeLane::serial(d, q);
        let budget = GraphBudget {
            transient: limit,
            compute: 0,
            transfer: None,
            total: None,
        };
        // The caller owns the encoder. Use the reusable callback layout,
        // which keeps the color hooks outside private heap activation.
        let inline = OverlapArena::compile(&lane, &self.graph, budget, None)?;
        self.split(inline.arena().plan())?;
        Ok(inline)
    }
    pub fn bind(
        &self,
        computed: &mut OverlapArena,
        ctx: &SceneExtensionPrepare<'_>,
    ) -> Result<(), String> {
        for (&id, &input) in &self.captures {
            if computed.arena().plan().lifetime(id).is_some() {
                let sampled = ctx
                    .frame
                    .capture(input)
                    .ok_or_else(|| format!("unavailable feature capture {}", input.name))?;
                computed.import_texture(id, sampled.view.texture())?;
            }
        }
        computed.bind_inline()
    }
    pub fn release(&self, computed: &mut OverlapArena) {
        for &id in self.captures.keys() {
            computed.release_inline(id);
        }
    }
}
