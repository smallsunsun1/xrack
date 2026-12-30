use super::*;
use effect::Emitter;
use fx::{Key, Operation};

struct Chart {
    t0: f32,
    span: f32,
    min: f32,
    range: f32,
}
impl Chart {
    fn new(keys: &[Key], channel: usize) -> Self {
        let t0 = keys[0].time.min(0.);
        let span = (keys[keys.len() - 1].time.max(1.) - t0).max(0.001);
        let lo = keys.iter().map(|p| p.value[channel]).fold(0f32, f32::min);
        let hi = keys
            .iter()
            .map(|p| p.value[channel])
            .fold(0.001f32, f32::max);
        let margin = (hi - lo) * 0.11;
        Self {
            t0,
            span,
            min: lo - margin,
            range: hi - lo + 2. * margin,
        }
    }
    fn pos(&self, t: f32, value: f32) -> [f32; 2] {
        [
            232. * (t - self.t0) / self.span,
            72. * (1. - (value - self.min) / self.range),
        ]
    }
}
fn sample(keys: &[Key], t: f32) -> fx::V4 {
    let next = keys.partition_point(|v| v.time <= t);
    if next == 0 {
        return keys[0].value;
    }
    if next >= keys.len() {
        return keys[keys.len() - 1].value;
    }
    keys[next - 1].between(keys[next], t)
}
impl Emitter {
    fn curve_keys(&self) -> Option<&[Key]> {
        let nodes = &self.page().ok()?.get(self.doc.asset()).ok()?.nodes;
        let node = nodes.iter().find(|n| n.id == self.selected)?;
        match &node.kind {
            Operation::Curve(keys) if !keys.is_empty() && !self.links => Some(keys),
            _ => None,
        }
    }
    pub fn chart(&self, ui: &mut AtelierDesk) {
        ui.set_channel(self.channel as i64);
        let Some(keys) = self.curve_keys() else {
            ui.set_key_points(vec![]);
            ui.set_key_line(String::new());
            return;
        };
        let chart = Chart::new(keys, self.channel);
        let mut path = String::new();
        for i in 0..=116 {
            let t = chart.t0 + i as f32 / 116. * chart.span;
            let [x, y] = chart.pos(t, sample(keys, t)[self.channel]);
            let _ = write!(path, "{}{x:.2} {y:.2} ", if i == 0 { "M" } else { "L" });
        }
        ui.set_key_line(path);
        ui.set_key_points(
            keys.iter()
                .map(|k| {
                    let [x, y] = chart.pos(k.time, k.value[self.channel]);
                    StrokeDot {
                        x: x.into(),
                        y: y.into(),
                        radius: 5.,
                        tone: Color(panel::MINT),
                    }
                })
                .collect(),
        );
    }
    fn set_keys(&mut self, keys: Vec<Key>) -> Result<()> {
        let page = self.page()?;
        let inputs = page
            .get(self.doc.asset())?
            .nodes
            .iter()
            .find(|n| n.id == self.selected)
            .ok_or("Choose a curve")?
            .inputs
            .clone();
        self.doc
            .replace(&page, self.selected, Operation::Curve(keys), inputs)
    }
    pub fn move_key(&mut self, n: usize, channel: usize, dx: f32, dy: f32) -> Result<()> {
        let mut keys = self.curve_keys().ok_or("Choose a curve")?.to_vec();
        if n >= keys.len() || channel >= 4 {
            return Err("Unknown curve handle".into());
        }
        let chart = Chart::new(&keys, channel);
        let left = if n > 0 {
            keys[n - 1].time + 1e-6
        } else {
            chart.t0
        };
        let right = if n + 1 < keys.len() {
            keys[n + 1].time - 1e-6
        } else {
            chart.t0 + chart.span
        };
        if right > left {
            keys[n].time = (keys[n].time + dx * chart.span / 232.).clamp(left, right);
        }
        keys[n].value[channel] -= dy * chart.range / 72.;
        self.set_keys(keys)
    }
    pub fn key_count(&mut self, add: bool) -> Result<()> {
        let mut keys = self.curve_keys().ok_or("Choose a curve")?.to_vec();
        if add {
            let i = keys
                .windows(2)
                .enumerate()
                .max_by(|(_, a), (_, b)| {
                    (a[1].time - a[0].time).total_cmp(&(b[1].time - b[0].time))
                })
                .map(|p| p.0);
            let t = i.map_or_else(
                || keys[0].time + 1.,
                |i| 0.5 * (keys[i + 1].time + keys[i].time),
            );
            keys.insert(i.map_or(1, |n| n + 1), Key::linear(t, sample(&keys, t)));
        } else if keys.len() > 1 {
            keys.remove(keys.len() / 2);
        } else {
            return Err("A curve needs at least one key".into());
        }
        self.set_keys(keys)
    }
}
