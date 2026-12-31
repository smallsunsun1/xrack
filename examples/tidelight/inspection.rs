//! Browse the captured scene without modifying its simulation or game bus.
//! A view can be pinned while the game continues to submit new frames.
use crate::FxLine;
use crate::{
    Result, Tidelight,
    effects::{EmitterStats, SceneFrame, SceneStats, TraceFilter},
    fx::Source,
    harbor::Harbor,
};
use std::collections::BTreeSet;

const PAGE: usize = 6;
#[derive(Default)]
pub struct Inspector {
    resource: Option<String>,
    camera: Option<String>,
    channel: Option<String>,
    name: Option<String>,
    instance: Option<Source>,
    page: usize,
}

fn cycle<T: Ord + Clone>(value: &mut Option<T>, options: impl Iterator<Item = T>) {
    let values: BTreeSet<T> = options.collect();
    *value = values
        .into_iter()
        .find(|next| value.as_ref().is_none_or(|current| next > current));
}

type Line<'a> = (&'a SceneStats, usize, &'a EmitterStats);
impl Inspector {
    pub fn channel<'a>(&self, emitter: &'a EmitterStats) -> &'a str {
        emitter
            .channels
            .iter()
            .find(|key| Some(*key) == self.channel.as_ref())
            .or_else(|| emitter.channels.first())
            .map_or("", String::as_str)
    }
    fn lines<'a>(&self, frame: &'a SceneFrame) -> Vec<Line<'a>> {
        let query = TraceFilter {
            resource: self.resource.as_deref(),
            source: self.instance,
            camera: self.camera.as_deref(),
            channel: self.channel.as_deref(),
            emitter: self.name.as_deref(),
        };
        let mut out = vec![];
        for row in frame.matching(query) {
            if self
                .camera
                .as_ref()
                .is_some_and(|v| !row.cameras.contains(v))
                || self.resource.as_ref().is_some_and(|v| *v != row.resource)
            {
                continue;
            }
            for (i, e) in row.emitters.iter().enumerate() {
                if self.name.as_ref().is_none_or(|n| e.name == *n)
                    && self.channel.as_ref().is_none_or(|c| e.channels.contains(c))
                {
                    out.push((row, i, e));
                }
            }
        }
        out
    }
    pub fn keys(&self, frame: &SceneFrame) -> Vec<(Source, usize)> {
        self.lines(frame)
            .into_iter()
            .map(|(r, i, _)| (r.source, i))
            .collect()
    }
    fn offset(&self, count: usize) -> usize {
        self.page.min(count.saturating_sub(1) / PAGE)
    }
    pub fn publish(&self, ui: &mut Tidelight, game: &Harbor) {
        let rows = game
            .capture()
            .map(|frame| self.lines(frame))
            .unwrap_or_default();
        let start = self.offset(rows.len());
        ui.set_fx_total(rows.len() as i64);
        ui.set_fx_page((start + 1) as i64);
        ui.set_fx_pages(rows.len().div_ceil(PAGE).max(1) as i64);
        ui.set_where_asset(self.resource.clone().unwrap_or_default());
        ui.set_where_source(
            self.instance
                .map_or_else(String::new, |id| format!("#{}", id.0)),
        );
        ui.set_where_camera(self.camera.clone().unwrap_or_default());
        ui.set_where_event(self.channel.clone().unwrap_or_default());
        ui.set_where_emitter(self.name.clone().unwrap_or_default());
        ui.set_fx_instances(
            rows.iter()
                .skip(PAGE * start)
                .take(PAGE)
                .map(|&(row, i, layer)| FxLine {
                    id: row.source.0.to_string(),
                    title: layer.name.clone(),
                    channel: self.channel(layer).into(),
                    used: i64::from(layer.slots),
                    wanted: i64::from(layer.requested),
                    action: format!("observe/{}/{}", row.source.0, i),
                    active: row.source == game.inspected && i == game.emitter,
                })
                .collect::<Vec<_>>(),
        );
    }
    fn filter(&mut self, action: &str, frame: &SceneFrame) -> Result<()> {
        let rows = frame.rows.iter();
        let emitters = rows.clone().flat_map(|row| row.emitters.iter());
        match action {
            "filter-next" | "filter-prev" => {
                let total = self.lines(frame).len();
                let count = total.div_ceil(PAGE).max(1);
                self.page = (self.offset(total)
                    + if action == "filter-next" {
                        1
                    } else {
                        count - 1
                    })
                    % count;
                return Ok(());
            }
            "filter-asset" => cycle(&mut self.resource, rows.map(|s| s.resource.clone())),
            "filter-camera" => cycle(
                &mut self.camera,
                rows.flat_map(|s| s.cameras.iter().cloned()),
            ),
            "filter-source" => cycle(&mut self.instance, rows.map(|s| s.source)),
            "filter-emitter" => cycle(&mut self.name, emitters.map(|e| e.name.clone())),
            "filter-event" => cycle(
                &mut self.channel,
                emitters.flat_map(|e| e.channels.iter().cloned()),
            ),
            "filter-clear" => *self = Self::default(),
            _ => return Err("Unknown effects filter".into()),
        }
        self.page = 0;
        Ok(())
    }
}

impl Harbor {
    pub(crate) fn observe(&mut self, source: Source, index: usize) -> Result<()> {
        let slot = self
            .capture()
            .and_then(|f| f.rows.iter().find(|v| v.source == source))
            .and_then(|row| {
                row.emitters
                    .get(index)
                    .filter(|e| e.physical != 0)
                    .map(|_| {
                        row.emitters
                            .iter()
                            .take(index)
                            .map(|e| e.physical)
                            .sum::<u32>()
                    })
            })
            .or_else(|| {
                self.graph
                    .program(source)?
                    .emitters
                    .get(index)
                    .filter(|e| e.count != 0)
                    .map(|e| e.start)
            });
        if self.scene.contains(self.inspected) {
            self.scene.watch(self.inspected, None)?;
        }
        self.inspected = source;
        self.emitter = index;
        if self.stats && self.scene.contains(source) {
            self.scene.watch(source, slot)?;
        }
        Ok(())
    }
    pub(crate) fn inspect_command(&mut self, op: &str) -> Result<()> {
        if !self.stats {
            return Ok(());
        }
        if op.starts_with("filter-") {
            let mut panel = std::mem::take(&mut self.inspector);
            let result = self
                .capture()
                .map_or(Ok(()), |frame| panel.filter(op, frame));
            self.inspector = panel;
            return result;
        }
        let Some((id, index)) = op.strip_prefix("observe/").and_then(|v| v.split_once('/')) else {
            return Err("Select an emitter row".into());
        };
        let source = Source(id.parse().map_err(|_| "Invalid instance")?);
        let index = index.parse().map_err(|_| "Invalid emitter")?;
        // A shared listener may have retired since pointer down.
        if self.capture().is_some_and(|f| {
            f.rows
                .iter()
                .any(|row| row.source == source && index < row.emitters.len())
        }) {
            self.observe(source, index)?;
        }
        Ok(())
    }
}
