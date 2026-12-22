use super::{GameSettings, invalid};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use xrack_runtime::GamepadEvent;

/// Stable player identity with one optional placement per scene. A menu
/// can have no placement. Physical controller IDs never enter saved data.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Seat {
    pub id: String,
    pub actors: BTreeMap<String, u32>,
    #[serde(default)]
    pub carry: Vec<String>,
    #[serde(default)]
    pub carry_vitals: bool,
    #[serde(default)]
    pub keyboard: bool,
    #[serde(default)]
    pub touch: bool,
    #[serde(default)]
    pub gamepad: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    #[default]
    Shared,
    Auto,
    Horizontal,
    Vertical,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub actor: u32,
    pub bounds: [u32; 4],
}
impl Viewport {
    /// Points on a shared border belong to exactly one viewport.
    pub fn local(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        let [x, y, w, h] = self.bounds.map(f64::from);
        let [u, v] = point;
        (x <= u && u < x + w && y <= v && v < y + h).then(|| [(u - x) / w, (v - y) / h])
    }
}
#[derive(Clone, Debug, Default)]
pub struct LocalPlayers {
    devices: BTreeMap<i64, String>,
}
impl LocalPlayers {
    pub fn assigned(&self, device: i64) -> Option<&str> {
        self.devices.get(&device).map(String::as_str)
    }
    pub fn join(&mut self, cfg: &GameSettings, device: i64, id: &str) -> io::Result<()> {
        if !cfg.players.iter().any(|s| s.id == id && s.gamepad)
            || self
                .devices
                .iter()
                .any(|(&d, n)| d != device && n == id || d == device && n != id)
        {
            return Err(invalid("Choose a free controller and player"));
        }
        self.devices.insert(device, id.to_owned());
        Ok(())
    }
    pub fn disconnect(&mut self, device: i64) -> Option<String> {
        self.devices.remove(&device)
    }
    /// Unknown releases cannot claim a seat. A disconnect goes to the original
    /// owner even while their scene is being suspended.
    pub fn route(&mut self, cfg: &GameSettings, scene: &str, event: &GamepadEvent) -> Option<u32> {
        if !event.connected {
            let owner = self.disconnect(event.device)?;
            return cfg.actor(&owner, scene);
        }
        if self.assigned(event.device).is_none() {
            let seat = cfg
                .players
                .iter()
                .filter(|s| s.gamepad && s.actors.contains_key(scene))
                .find(|s| !self.devices.values().any(|n| n == &s.id))?;
            self.join(cfg, event.device, &seat.id).ok()?;
        }
        cfg.actor(self.assigned(event.device)?, scene)
    }
    pub fn viewports(cfg: &GameSettings, level: &str, size: [u32; 2]) -> Vec<Viewport> {
        let [w, h] = size;
        if w == 0 || h == 0 {
            return vec![];
        }
        let ids: Vec<_> = cfg
            .players
            .iter()
            .filter_map(|p| p.actors.get(level).copied())
            .collect();
        let n = if cfg.views == Split::Shared {
            ids.len().min(1)
        } else {
            ids.len()
        };
        let side = cfg.views == Split::Vertical || cfg.views == Split::Auto && w >= h;
        let split = |span: u32, i: usize| {
            if i == 0 {
                (0, span / 2)
            } else {
                (span / 2, span - span / 2)
            }
        };
        ids.into_iter()
            .take(n)
            .enumerate()
            .filter_map(|(i, actor)| {
                let bounds = match n {
                    1 => [0, 0, w, h],
                    2 if side => {
                        let (x, width) = split(w, i);
                        [x, 0, width, h]
                    }
                    2 => {
                        let (y, height) = split(h, i);
                        [0, y, w, height]
                    }
                    _ => {
                        let (x, width) = if n == 3 && i == 2 {
                            (0, w)
                        } else {
                            split(w, i % 2)
                        };
                        let (y, height) = split(h, i / 2);
                        [x, y, width, height]
                    }
                };
                (bounds[2] > 0 && bounds[3] > 0).then_some(Viewport { actor, bounds })
            })
            .collect()
    }
}
