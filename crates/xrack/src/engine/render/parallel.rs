//! Worker-side instance conversion. Borrow only immutable rows and slot
//! identities. The calling thread validates and publishes to the GPU.
use super::*;
use crate::ecs::ComputeBudget;

pub(in crate::engine) enum Projection {
    Unchanged,
    Changed(Delta),
    Full(PreparedProjection),
}
pub(in crate::engine) struct Work<'a> {
    world: &'a World,
    time: FixedTime,
    input: DeltaInput<'a>,
    schema: RenderSchema,
    cursor: Option<Revision>,
    sample_changed: bool,
    output: Option<Result<Projection, String>>,
}
impl Work<'_> {
    fn prepare(&self) -> Result<Projection, String> {
        let w = self.world;
        if let Some(cursor) = self.cursor {
            if !self.sample_changed && w.revision() == cursor {
                return Ok(Projection::Unchanged);
            }
            if let Some(delta) =
                self.input
                    .gather(w, self.time, 1., cursor, self.sample_changed, |key| {
                        self.schema.rules.get(&key)
                    })?
            {
                return Ok(Projection::Changed(delta));
            }
        }
        self.schema
            .clone()
            .prepare(w, self.time, 1.)
            .map(Projection::Full)
    }
}
pub(in crate::engine) fn prepare(
    mut jobs: Vec<Work<'_>>,
    pool: &ComputeBudget,
) -> Vec<Result<Projection, String>> {
    pool.for_each_scoped(&mut jobs, |job| job.output = Some(job.prepare()));
    jobs.into_iter()
        .map(|j| {
            j.output
                .unwrap_or_else(|| Err("Missing world projection".into()))
        })
        .collect()
}
impl RenderWorld {
    pub(in crate::engine) fn work<'a>(&'a self, w: &'a World, time: FixedTime) -> Work<'a> {
        Work {
            world: w,
            time,
            input: self.delta_input(),
            schema: self.schema(),
            cursor: self.incremental_cursor(w, time, 1.),
            sample_changed: self.last_sample != Some((time, 1.)),
            output: None,
        }
    }
    pub(in crate::engine) fn commit(
        &mut self,
        w: &World,
        time: FixedTime,
        limits: MemoryLimits,
        output: Projection,
    ) -> Result<Extraction, String> {
        match output {
            Projection::Unchanged => Ok(Extraction {
                visible: self.locations.len(),
                batches: self.batches().count(),
                ..Default::default()
            }),
            Projection::Changed(delta) => self.apply_delta(w, time, 1., delta, limits),
            Projection::Full(full) => self.publish(w, full, limits),
        }
    }
}
