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

struct Tab {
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
}

impl Bench {
    pub(super) fn remember(&mut self, ui: &Studio) {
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
        ui.set_work_seconds(0.);
        ui.set_work_yaw(0.45);
        b.tabs.active = None;
        if b.mode == 1 || b.mode == 3 && b.model.is_none() {
            return;
        }
        if let Some(tab) = b.tabs.open.iter().find(|t| t.key == key) {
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
                rig: Default::default(),
                channel: 0,
                axis: None,
                clip: String::new(),
                seconds: 0.,
                yaw: 0.45,
            });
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
                "预制",
                "网格",
                "材质",
                "动画",
                "物理",
                "混合",
                "重定向",
                "粒子",
            ][t.key.mode as usize];
            let name = t.key.actor.map_or_else(
                || t.key.model.clone().unwrap_or_default(),
                |id| title(self.doc.current(), id),
            );
            row(
                &mut rows,
                i as i64,
                format!("{kind}   {name}"),
                tabs.active.as_ref() == Some(&t.key),
            );
        }
        ui.set_work_tabs(rows);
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
            .ok_or_else(|| invalid("资产标签已关闭"))?
            .key
            .clone();
        if close {
            self.bench.tabs.open.remove(index);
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
            return Err(invalid("资源已移除"));
        }
        self.open_page(ui, key.mode, key.model.filter(|_| key.mode == 3))
    }
}
