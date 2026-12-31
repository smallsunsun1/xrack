//! Direct manipulation of frequent recipe and smoke settings. Pointer and
//! keyboard edits share the same quantization and draft validation.
use super::*;
use atelier_ui::WorkRow;
use fx::{EffectRecipe, Medium};

struct Range {
    key: &'static str,
    lo: f32,
    hi: f32,
    step: f32,
    value: f32,
}
impl Range {
    fn new(key: &'static str, value: f32, lo: f32, hi: f32, step: f32) -> Self {
        Self {
            key,
            value,
            lo,
            hi,
            step,
        }
    }
    fn item(&self, i: usize) -> WorkRow {
        let fraction = ((self.value - self.lo) / (self.hi - self.lo)).clamp(0., 1.);
        WorkRow {
            id: i as i64,
            title: self.key.into(),
            detail: String::new(),
            amount: if self.step >= 1. {
                format!("{:.0}", self.value)
            } else {
                format!("{:.2}", self.value)
            },
            tone: Color([MINT, BLUE, PLUM, WARM][i / 2]),
            active: self.value < self.hi,
            marked: self.value > self.lo,
            fraction: f64::from(fraction),
        }
    }
    fn adjust(&self, amount: usize) -> Result<f32> {
        let aim = match amount {
            0..=1000 => self.lo + (self.hi - self.lo) * amount as f32 / 1000.,
            1001 => self.value - self.step,
            1002 => self.value + self.step,
            _ => return Err("Unknown effect adjustment".into()),
        };
        Ok(((aim / self.step).round() * self.step).clamp(self.lo, self.hi))
    }
}
enum Draft {
    Recipe(EffectRecipe),
    Volume(Box<Medium>),
}
impl Draft {
    fn read(w: &Work) -> Result<Self> {
        match w.pane.as_str() {
            "generate" => Ok(Self::Recipe(w.parameters()?)),
            "fluid" => Ok(Self::Volume(Box::new(w.draft_fluid()?))),
            _ => Err("Preview the draft before adjusting its values".into()),
        }
    }
    fn fields(&self) -> [Range; 8] {
        let field = Range::new;
        match self {
            Self::Recipe(r) => [
                field("density", r.density, 0.05, 8., 0.05),
                field(
                    "arms",
                    r.arms as f32,
                    1.,
                    if r.pattern.volume() { 32. } else { 48. },
                    1.,
                ),
                field("speed", r.speed, 0.1, 6., 0.05),
                field("scale", r.scale, 0.05, 16., 0.05),
                field("twist", r.twist, -8., 8., 0.05),
                field("spread", r.spread, 0., 3., 0.01),
                field("trails", r.trails as f32, 0., 64., 1.),
                field(
                    "gain",
                    r.palette.iter().flatten().copied().fold(0., f32::max),
                    0.1,
                    64.,
                    0.1,
                ),
            ],
            Self::Volume(m) => [
                field("steps", m.transport.substeps as f32, 1., 8., 1.),
                field("pressure", m.iterations as f32, 1., 80., 1.),
                field(
                    "turbulence",
                    m.turbulence,
                    0.,
                    (16. * m.grid.step[1] * m.grid.size[1] as f32)
                        .max(m.turbulence)
                        .clamp(1., 1e6),
                    0.1,
                ),
                field("confinement", m.confinement, 0., 50., 0.1),
                field(
                    "extinction",
                    m.optics.extinction,
                    0.,
                    m.optics
                        .extinction
                        .max((32. / (m.grid.step[1] * m.grid.size[1] as f32)).clamp(0.1, 4096.)),
                    0.01,
                ),
                field(
                    "exposure",
                    m.optics.exposure,
                    0.,
                    m.optics.exposure.max(8.),
                    0.05,
                ),
                field("detail", m.optics.detail, 0., 1., 0.01),
                field("thermal", m.optics.thermal, 0., 1., 0.01),
            ],
        }
    }
    fn edit(&mut self, k: &str, v: f32) -> Result<()> {
        match self {
            Self::Recipe(r) => match k {
                "density" => r.density = v,
                "arms" => r.arms = v as u32,
                "speed" => r.speed = v,
                "scale" => r.scale = v,
                "twist" => r.twist = v,
                "spread" => r.spread = v,
                "trails" => {
                    r.trails = if v == 1. {
                        if r.trails == 0 { 2 } else { 0 }
                    } else {
                        v as u32
                    }
                }
                "gain" => {
                    let peak = r.palette.iter().flatten().copied().fold(0., f32::max);
                    if peak > 0. {
                        for v0 in r.palette.iter_mut().flatten() {
                            *v0 = (*v0 / peak * v).clamp(0., 64.);
                        }
                    } else {
                        r.palette = [[v; 3]; 3];
                    }
                }
                _ => return Err("No such recipe field".into()),
            },
            Self::Volume(m) => match k {
                "steps" => m.transport.substeps = v as u32,
                "pressure" => m.iterations = v as u32,
                "turbulence" => m.turbulence = v,
                "confinement" => m.confinement = v,
                "extinction" => m.optics.extinction = v,
                "exposure" => m.optics.exposure = v,
                "detail" => m.optics.detail = v,
                "thermal" => m.optics.thermal = v,
                _ => return Err("No such volume field".into()),
            },
        }
        Ok(())
    }
}
impl Work {
    pub(super) fn dials(&self) -> Vec<WorkRow> {
        if self.gallery.stats.is_some() || self.gallery.preview.is_none() {
            return vec![];
        }
        let Ok(d) = Draft::read(self) else {
            return vec![];
        };
        d.fields()
            .iter()
            .enumerate()
            .map(|(i, v)| v.item(i))
            .collect()
    }
}
impl Session {
    pub(super) fn tune(&mut self, code: usize) -> Result<()> {
        let mut d = Draft::read(&self.work)?;
        let controls = d.fields();
        let item = controls.get(code / 1024).ok_or("Unknown control")?;
        d.edit(item.key, item.adjust(code % 1024)?)?;
        let saved = self.work.code.clone();
        self.work.code = match &d {
            Draft::Recipe(r) => serde_json::to_string_pretty(r),
            Draft::Volume(m) => serde_json::to_string_pretty(m),
        }
        .map_err(err)?;
        if let Err(e) = self.preview_gallery() {
            self.work.code = saved;
            return Err(e);
        }
        Ok(())
    }
}
