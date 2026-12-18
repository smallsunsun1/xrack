//! View state is local to a scene and an asset. Never restore component data
//! from a tab over a document that may have changed through undo or reload.
use super::{Bench, Editor, Entry, Studio, invalid, row, title};
use std::io;

#[derive(Clone, PartialEq, Eq)]
struct Key {
    level: usize,
    mode: i64,
    actor: Option<u32>,
    model: Option<String>,
}

// A page keeps its own unapplied draft and the exact authored input it
// started from. Never replay drafts over a changed source after undo.
#[derive(Clone)]
enum Draft {
    Body(super::play::Collider, bool, super::play::JointLink),
    Space(xrack_game::animation::BlendSpace, usize, u32),
    Mapping(super::transfer::Mapping),
    Effect(super::effects::Draft),
    Instance(super::surface::Draft),
    None,
}
impl Draft {
    fn capture(b: &Bench) -> Self {
        match b.mode {
            6 => Self::Body(b.shape, b.gravity, b.joint.clone()),
            7 => Self::Space(b.space.clone(), b.direction, b.blend_state),
            8 => Self::Mapping(b.mapping.clone()),
            9 => Self::Effect(b.effect.clone()),
            10 => Self::Instance(b.surface.clone()),
            _ => Self::None,
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Body(a, b, c), Self::Body(x, y, z)) => a == x && b == y && c == z,
            (Self::Space(a, ..), Self::Space(x, ..)) => a == x,
            (Self::Effect(a), Self::Effect(x)) => a.effect == x.effect,
            (Self::Instance(a), Self::Instance(x)) => a.instance == x.instance,
            (Self::Mapping(a), Self::Mapping(x)) => a == x,
            (Self::None, Self::None) => true,
            _ => false,
        }
    }
    fn restore(self, b: &mut Bench) {
        match self {
            Self::Body(c, g, j) => {
                b.shape = c;
                b.gravity = g;
                b.joint = j;
            }
            Self::Space(s, d, node) => {
                b.blend_state = node;
                b.space = s;
                b.direction = d;
            }
            Self::Mapping(m) => b.mapping = m,
            Self::Effect(e) => b.effect = e,
            Self::Instance(m) => b.surface = m,
            Self::None => {}
        }
    }
}
/// The workspace records identity and camera state, never uncommitted component data.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Pin {
    scene: String,
    mode: i64,
    actor: Option<u32>,
    model: Option<String>,
    yaw: f64,
    seconds: f64,
    clip: String,
    channel: usize,
    axis: Option<usize>,
}
struct Tab {
    undo: Vec<Draft>,
    redo: Vec<Draft>,
    pinned: bool,
    base: Draft,
    pending: Option<Draft>,
    key: Key,
    channel: usize,
    axis: Option<usize>,
    clip: String,
    seconds: f64,
    yaw: f64,
    rig: super::motion::Controls,
}

#[derive(Default)]
pub(super) struct Tabs {
    open: Vec<Tab>,
    active: Option<Key>,
    closed: Vec<Tab>,
}

impl Bench {
    pub(super) fn sync_draft(&mut self, applied: bool) {
        if self.mode == 0 {
            return;
        }
        let current = Draft::capture(self);
        if let Some(tab) = self
            .tabs
            .open
            .iter_mut()
            .find(|t| Some(&t.key) == self.tabs.active.as_ref())
        {
            if applied {
                tab.undo.clear();
                tab.redo.clear();
                tab.base = current;
                tab.pending = None;
            } else {
                tab.pending = (!tab.base.same(&current)).then_some(current);
            }
        }
    }
    pub(super) fn remember(&mut self, ui: &Studio) {
        if self.mode == 0 {
            return;
        }
        self.sync_draft(false);
        let Some(key) = self.tabs.active.as_ref() else {
            return;
        };
        if let Some(tab) = self.tabs.open.iter_mut().find(|t| &t.key == key) {
            tab.rig = self.rig.clone();
            tab.channel = self.channel;
            tab.axis = self.axis;
            tab.clip = ui.get_work_data().clip;
            tab.seconds = ui.get_work_seconds();
            tab.yaw = ui.get_work_yaw();
        }
    }
}

impl Editor {
    pub(super) fn enter_asset(&mut self, ui: &mut Studio) {
        let b = &mut self.bench;
        let key = Key {
            level: self.levels.index,
            mode: b.mode,
            actor: if b.mode == 3 { None } else { b.actor },
            model: b.model.clone(),
        };
        ui.set_work_seconds(if b.mode == 9 { 0.85 } else { 0. });
        ui.set_work_yaw(0.45);
        b.tabs.active = None;
        if b.mode == 1 || b.mode == 3 && b.model.is_none() {
            return;
        }
        let base = Draft::capture(b);
        let mut restore = None;
        if let Some(tab) = b.tabs.open.iter_mut().find(|t| t.key == key) {
            if tab.base.same(&base) {
                restore = tab.pending.clone();
            } else {
                tab.pending = None;
                tab.undo.clear();
                tab.redo.clear();
                tab.base = base;
            }
            if matches!(b.mode, 7..=9) {
                ui.set_work_seconds(tab.seconds);
            }
            ui.set_work_yaw(tab.yaw);
            if b.mode == 5
                && let Some(model) = b.model.as_ref().and_then(|k| self.assets.get(k))
                && let Some(i) = model
                    .animation_clip_selectors()
                    .snapshot()
                    .iter()
                    .position(|n| n == &tab.clip)
            {
                b.rig = tab.rig.clone();
                b.clip = i;
                b.channel = tab.channel;
                b.axis = tab.axis;
                ui.set_work_seconds(tab.seconds);
            }
        } else {
            b.tabs.open.push(Tab {
                key: key.clone(),
                pinned: false,
                undo: vec![],
                redo: vec![],
                base,
                pending: None,
                rig: Default::default(),
                channel: 0,
                axis: None,
                clip: String::new(),
                seconds: 0.,
                yaw: 0.45,
            });
        }
        if let Some(d) = restore {
            d.restore(b);
        }
        b.tabs.active = Some(key);
    }

    pub(super) fn show_tabs(&self, ui: &mut Studio) {
        let mut rows = Vec::<Entry>::new();
        let tabs = &self.bench.tabs;
        for (i, t) in tabs
            .open
            .iter()
            .enumerate()
            .filter(|(_, t)| t.key.level == self.levels.index)
        {
            let kind = [
                "",
                "",
                "Prefab",
                "Meshes",
                "Material",
                "Animation",
                "Physics",
                "Blend",
                "Retarget",
                "Particles",
                "Material instance",
            ][t.key.mode as usize];
            let name = t.key.actor.map_or_else(
                || t.key.model.clone().unwrap_or_default(),
                |id| title(self.doc.current(), id),
            );
            row(
                &mut rows,
                i as i64,
                format!(
                    "{}{}{kind}   {name}",
                    if t.pinned { "★ " } else { "" },
                    if t.pending.is_some() { "● " } else { "" }
                ),
                tabs.active.as_ref() == Some(&t.key),
            );
        }
        ui.set_work_tabs(rows);
    }

    pub(super) fn asset_command(
        &mut self,
        ui: &mut Studio,
        verb: &str,
    ) -> io::Result<&'static str> {
        self.bench.remember(ui);
        let level = self.levels.index;
        let t = &mut self.bench.tabs;
        if verb == "wb-doc-reopen" {
            let index = t
                .closed
                .iter()
                .rposition(|v| v.key.level == level)
                .ok_or_else(|| invalid("No recently closed tabs"))?;
            let tab = t.closed.remove(index);
            let slot = t
                .open
                .iter()
                .position(|v| v.key == tab.key)
                .unwrap_or_else(|| {
                    t.open.push(tab);
                    t.open.len() - 1
                });
            self.select_asset(ui, slot, false)?;
            return Ok("Asset reopened");
        }
        let i = t
            .open
            .iter()
            .position(|tab| Some(&tab.key) == t.active.as_ref() && tab.key.level == level)
            .ok_or_else(|| invalid("Select an asset document"))?;
        match verb {
            "wb-doc-pin" => {
                t.open[i].pinned = !t.open[i].pinned;
                if let Err(e) = self.save_pins() {
                    self.bench.tabs.open[i].pinned = !self.bench.tabs.open[i].pinned;
                    return Err(e);
                }
            }
            "wb-doc-prev" | "wb-doc-next" => {
                let len = t.open.len();
                let next = (1..=len)
                    .map(|n| {
                        if verb == "wb-doc-next" {
                            (i + n) % len
                        } else {
                            (i + len - n) % len
                        }
                    })
                    .find(|&j| t.open[j].key.level == level)
                    .ok_or_else(|| invalid("No documents"))?;
                self.select_asset(ui, next, false)?;
            }
            "wb-doc-only" => {
                for j in (0..t.open.len()).rev() {
                    if j != i
                        && t.open[j].key.level == level
                        && !t.open[j].pinned
                        && t.open[j].pending.is_none()
                    {
                        let item = t.open.remove(j);
                        t.closed.push(item);
                    }
                }
                if t.closed.len() > 16 {
                    t.closed.drain(..t.closed.len() - 16);
                }
                return Ok("Other unpinned tabs without drafts closed");
            }
            "wb-doc-discard" => {
                t.open[i].pending = None;
                t.open[i].undo.clear();
                t.open[i].redo.clear();
                t.active = None;
                self.select_asset(ui, i, false)?;
                return Ok("Unapplied changes discarded");
            }
            _ => return Err(invalid("Invalid document action")),
        }
        Ok("Asset document updated")
    }
    pub(super) fn select_asset(
        &mut self,
        ui: &mut Studio,
        index: usize,
        close: bool,
    ) -> io::Result<()> {
        let key = self
            .bench
            .tabs
            .open
            .get(index)
            .filter(|tab| tab.key.level == self.levels.index)
            .ok_or_else(|| invalid("Asset tab closed"))?
            .key
            .clone();
        if close {
            let tabs = &mut self.bench.tabs;
            if tabs.open[index].pinned {
                return Err(invalid("Unpin the document first"));
            }
            if tabs.open[index].pending.is_some() {
                return Err(invalid("Apply the draft or discard changes in Documents"));
            }
            tabs.closed.push(tabs.open.remove(index));
            if tabs.closed.len() > 16 {
                tabs.closed.remove(0);
            }
            if self.bench.tabs.active.as_ref() == Some(&key) {
                self.bench.tabs.active = None;
                self.bench_tab(ui, 1)?;
            }
            return Ok(());
        }
        if let Some(id) = key.actor {
            self.pick_actor(id)?;
        } else if !key
            .model
            .as_ref()
            .is_some_and(|m| self.assets.contains_key(m))
        {
            return Err(invalid("Asset removed"));
        }
        self.open_page(ui, key.mode, key.model.filter(|_| key.mode == 3))
    }
}

impl Editor {
    pub(crate) fn restore_pins(&mut self) {
        for pin in self.prefs.asset_pins.iter().take(64) {
            let Some(level) = self
                .levels
                .catalog
                .names()
                .iter()
                .position(|s| s == &pin.scene)
            else {
                continue;
            };
            if !(2..=10).contains(&pin.mode)
                || pin.axis.is_some_and(|a| a > 3)
                || !pin.seconds.is_finite()
                || !pin.yaw.is_finite()
            {
                continue;
            }
            if pin.mode == 3 {
                if !pin
                    .model
                    .as_ref()
                    .is_some_and(|k| self.assets.contains_key(k))
                {
                    continue;
                }
            } else if !self
                .level_map(level)
                .is_some_and(|map| map.objects.iter().any(|p| Some(p.id) == pin.actor))
            {
                continue;
            }
            let key = Key {
                level,
                mode: pin.mode,
                actor: pin.actor,
                model: pin.model.clone(),
            };
            if self.bench.tabs.open.iter().any(|t| t.key == key) {
                continue;
            }
            self.bench.tabs.open.push(Tab {
                key,
                base: Draft::None,
                pending: None,
                undo: vec![],
                redo: vec![],
                pinned: true,
                channel: pin.channel,
                axis: pin.axis,
                clip: pin.clip.clone(),
                yaw: pin.yaw,
                seconds: pin.seconds.max(0.),
                rig: Default::default(),
            });
        }
    }
    pub(super) fn save_pins(&mut self) -> io::Result<()> {
        let pins = self
            .bench
            .tabs
            .open
            .iter()
            .filter(|v| v.pinned)
            .map(|t| Pin {
                scene: self.levels.catalog.names()[t.key.level].clone(),
                mode: t.key.mode,
                actor: t.key.actor,
                model: t.key.model.clone(),
                yaw: t.yaw,
                seconds: t.seconds,
                clip: t.clip.clone(),
                channel: t.channel,
                axis: t.axis,
            })
            .collect::<Vec<_>>();
        if pins.len() > 64 {
            return Err(invalid("Pin up to 64 assets"));
        }
        if self.prefs.asset_pins != pins {
            let mut next = self.prefs.clone();
            next.asset_pins = pins;
            self.persist(next)?;
        }
        Ok(())
    }
    pub(super) fn record_asset_edit(
        &mut self,
        ui: &Studio,
        index: i64,
        action: &str,
        pos: [f64; 2],
    ) -> io::Result<&'static str> {
        let before = Draft::capture(&self.bench);
        let result = self.change_space(ui, index, action, pos)?;
        if !matches!(
            action,
            "wb-space-apply" | "wb-space-remove" | "wb-space-pad"
        ) && !before.same(&Draft::capture(&self.bench))
        {
            let t = &mut self.bench.tabs;
            if let Some(doc) = t
                .open
                .iter_mut()
                .find(|v| Some(&v.key) == t.active.as_ref())
            {
                if doc.undo.len() >= 32 {
                    doc.undo.remove(0);
                }
                doc.undo.push(before);
                doc.redo.clear();
            }
        }
        Ok(result)
    }
    pub(super) fn tree_history(&mut self, redo: bool) -> io::Result<&'static str> {
        let current = Draft::capture(&self.bench);
        let t = &mut self.bench.tabs;
        let doc = t
            .open
            .iter_mut()
            .find(|v| Some(&v.key) == t.active.as_ref())
            .ok_or_else(|| invalid("No document selected"))?;
        let (from, to) = if redo {
            (&mut doc.redo, &mut doc.undo)
        } else {
            (&mut doc.undo, &mut doc.redo)
        };
        let prior = from.pop().ok_or_else(|| invalid("No more draft history"))?;
        to.push(current);
        prior.restore(&mut self.bench);
        Ok("Blend draft updated. Apply to commit to the scene")
    }
}
