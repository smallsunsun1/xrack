//! Author sends by name. A compiled DAG determines signal order in the audio callback.
use super::{AudioMix, MixBus, SoundSource};
use std::collections::BTreeSet;
use xrack_ecs::Reflect;

pub const BUILTINS: [&str; 4] = ["music", "dialogue", "effects", "ambience"];
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct NamedBus {
    pub name: String,
    pub settings: MixBus,
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct SendRoute {
    pub from: String,
    pub to: String,
    pub percent: u32,
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Insert {
    pub bus: String,
    pub settings: MixBus,
}

pub(super) struct Routing {
    pub order: Vec<usize>,
    pub paths: Vec<Vec<(usize, f32)>>,
    pub direct: Vec<f32>,
    pub inserts: Vec<Vec<MixBus>>,
}

impl AudioMix {
    pub fn index(&self, name: &str) -> Option<usize> {
        BUILTINS
            .into_iter()
            .chain(self.extra.iter().map(|b| b.name.as_str()))
            .position(|n| n == name)
    }
    pub fn input_bus(&self, source: &SoundSource) -> Result<usize, &'static str> {
        if source.route.is_empty() {
            Ok(source.bus.index())
        } else {
            self.index(&source.route).ok_or("Unknown sound source bus")
        }
    }
    pub(super) fn plan(&self) -> Result<Routing, &'static str> {
        if self.extra.len() > 28 || self.sends.len() > 64 || self.inserts.len() > 64 {
            return Err("Audio graph exceeds limits");
        }
        let mut names = BTreeSet::from(BUILTINS);
        for b in &self.extra {
            if b.name.is_empty()
                || b.name.trim() != b.name
                || b.name.len() > 64
                || b.name.chars().any(char::is_control)
                || !names.insert(&b.name)
            {
                return Err("Invalid or duplicate audio bus name");
            }
        }
        let size = names.len();
        let mut paths = vec![Vec::new(); size];
        let mut direct = vec![100u32; size];
        let mut incoming = vec![0usize; size];
        let mut links = BTreeSet::new();
        for send in &self.sends {
            let a = self.index(&send.from).ok_or("Unknown source bus")?;
            let b = self.index(&send.to).ok_or("Unknown destination bus")?;
            if !links.insert((a, b)) || send.percent == 0 || send.percent > direct[a] {
                return Err("Duplicate or excessive audio send");
            }
            direct[a] -= send.percent;
            paths[a].push((b, send.percent as f32 * 0.01));
            incoming[b] += 1;
        }
        let mut order: Vec<_> = (0..size).filter(|&i| incoming[i] == 0).collect();
        let mut index = 0;
        while index < order.len() {
            for &(to, _) in &paths[order[index]] {
                incoming[to] -= 1;
                if incoming[to] == 0 {
                    order.push(to);
                }
            }
            index += 1;
        }
        if order.len() != size {
            return Err("Audio sends form a cycle");
        }
        let mut inserts = vec![Vec::new(); size];
        for i in &self.inserts {
            let index = self.index(&i.bus).ok_or("Unknown insert bus")?;
            if i.settings.send != 0 {
                return Err("Set delay sends on the bus, outside the insert chain");
            }
            if inserts[index].len() >= 8 {
                return Err("Too many inserts on a bus");
            }
            inserts[index].push(i.settings.clone());
        }
        Ok(Routing {
            order,
            paths,
            direct: direct.into_iter().map(|x| x as f32 * 0.01).collect(),
            inserts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{
        SoundClip,
        mix::{SceneMixer, SceneVoice},
    };
    use xrack_ecs::{Inspection, Reflect};
    #[test]
    fn named_graph_round_trips_and_renders_identical_split_blocks() -> std::io::Result<()> {
        let mut graph = AudioMix::default();
        graph.extra.push(NamedBus {
            name: "weapon".into(),
            settings: MixBus {
                gain: 50,
                ..Default::default()
            },
        });
        graph.inserts.push(Insert {
            bus: "weapon".into(),
            settings: MixBus {
                gain: 50,
                ..Default::default()
            },
        });
        graph.sends.push(SendRoute {
            from: "weapon".into(),
            to: "effects".into(),
            percent: 100,
        });
        graph.buses[2].gain = 50;
        let saved = AudioMix::from_fields(&Inspection::collect(&graph).stored)
            .map_err(std::io::Error::other)?;
        assert_eq!(saved, graph);
        let src = SoundSource {
            route: "weapon".into(),
            spatial: false,
            looping: true,
            ..Default::default()
        };
        let clip = SoundClip::from_stereo(vec![0.5; 2048].into())?;
        let voice = || SceneVoice {
            id: 1,
            settings: &src,
            clip: &clip,
            position: [0.; 3],
        };
        let mut stage = SceneMixer::new(&saved, 8)?;
        let mut full = vec![[0.; 2]; 257];
        stage.render(&saved, [voice()], [0.; 3], [1., 0., 0.], &mut full)?;
        assert_eq!(full[0], [0.0625, 0.0625]);
        let mut second = SceneMixer::new(&graph, 8)?;
        let mut split = vec![[0.; 2]; 257];
        for chunk in split.chunks_mut(31) {
            second.render(&graph, [voice()], [0.; 3], [1., 0., 0.], chunk)?;
        }
        assert_eq!(split, full);
        graph.sends.push(SendRoute {
            from: "effects".into(),
            to: "weapon".into(),
            percent: 20,
        });
        assert!(graph.validate().is_err());
        assert!(
            stage
                .render(&graph, [voice()], [0.; 3], [1., 0., 0.], &mut full)
                .is_err()
        );
        Ok(())
    }
}
