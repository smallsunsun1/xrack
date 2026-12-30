//! All paintings, sprites, levels, sounds, and graphs resolve through the
//! same external directory, both in a release and in Bazel runfiles.
use crate::{
    Result,
    art::*,
    fx,
    game::{Chapter, Kind, SCREEN, Thing},
    view,
};
#[cfg(not(target_arch = "wasm32"))]
use runfiles::{Runfiles, rlocation};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use xrack::game::liquid::{Basin, Recipe, Source as WaterSource};

pub struct Source {
    #[cfg(not(target_arch = "wasm32"))]
    root: PathBuf,
    #[cfg(target_arch = "wasm32")]
    pub pages: std::collections::BTreeMap<String, Vec<u8>>,
}
impl Source {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn locate() -> Result<Self> {
        let bundled = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("tide-content");
        if bundled.is_dir() {
            return Ok(Self { root: bundled });
        }
        let files = Runfiles::create()
            .map_err(|e| format!("Cannot locate tide-content beside game: {e}"))?;
        let item = rlocation!(files, env!("XRACK_TIDE_ROOT")).ok_or("Missing Tidelight content")?;
        Ok(Self {
            root: item.parent().ok_or("Missing course directory")?.to_owned(),
        })
    }
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        if name.starts_with('.')
            || name.is_empty()
            || !name
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'-' | b'.'))
        {
            return Err(format!("Invalid content key '{name}'"));
        }
        #[cfg(target_arch = "wasm32")]
        let data = self
            .pages
            .get(name)
            .cloned()
            .ok_or_else(|| format!("Missing external page {name}"))?;
        #[cfg(not(target_arch = "wasm32"))]
        let data = {
            let p = self.root.join(name);
            std::fs::read(p).map_err(|e| format!("Cannot read {name}: {e}"))?
        };
        if !xrack::game::asset_id::matches(name, &data) {
            return Err(format!("Damaged page {name}"));
        }
        Ok(data)
    }
    #[cfg(target_arch = "wasm32")]
    pub fn sounds(&self) -> String {
        String::new()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sounds(&self) -> String {
        format!(
            "{}/",
            self.root.to_string_lossy().replace(char::from(92), "/")
        )
    }
    fn course(
        &self,
        name: &str,
        number: usize,
        atlas: &str,
        art: &mut view::Artwork,
    ) -> Result<Chapter> {
        let index = WorldIndex::decode(&self.read(&format!("{name}.xrworld"))?)?;
        if index.atlas.as_deref() != Some(atlas)
            || index.layout.kind != GridKind::Orthogonal
            || index.layers.is_empty()
        {
            return Err("Choose a Tidelight world".into());
        }
        let mut map = index.world()?;
        let mut pager = Pager::new(&index)?;
        let parts = pager.plan(&map, index.chunks.iter().map(|(id, _)| *id))?;
        for ticket in parts {
            pager.accept(&ticket, self.read(&ticket.file)?)?;
        }
        if !pager.commit(&mut map)? {
            return Err("Level is still loading".into());
        }
        let numeric = |k: &str| {
            index
                .properties
                .get(k)
                .and_then(|v| v.as_u64())
                .ok_or_else(|| format!("Missing {k} in {name}"))
        };
        let width = numeric("length")? as f32;
        let quota = numeric("quota")?;
        if !(SCREEN[0]..=50000.).contains(&width)
            || quota == 0
            || numeric("chapter")? != number as u64
        {
            return Err("Invalid course metadata".into());
        }
        let start = index
            .properties
            .get("spawn")
            .and_then(|v| v.as_array())
            .filter(|s| s.len() == 2)
            .ok_or("Missing start point")?;
        let spawn = [
            start[0].as_f64().ok_or("Invalid X")? as f32,
            start[1].as_f64().ok_or("Invalid Y")? as f32,
        ];
        let image = index
            .properties
            .get("backdrop")
            .and_then(|v| v.as_str())
            .ok_or("Missing backdrop")?;
        let png = xrack_assets::decode_png(&self.read(image)?)?;
        let sky = art.textures.len() as u32;
        art.textures.push(Image::new(png.size, png.rgba)?);
        let mut population = Vec::new();
        for m in index.landmarks.iter().filter(|o| o.visible) {
            let kind = match m.class.as_str() {
                "crate" => Kind::Chest,
                "ember" => Kind::Ember,
                "seal" => Kind::Compass,
                "gate" => Kind::Gate,
                "crab" => Kind::Crab,
                "wasp" => Kind::Wasp,
                "bell" => Kind::Warden,
                "rock" => Kind::Reeds,
                "gear" => Kind::Gear,
                "roof" => Kind::Roof,
                "mast" => Kind::Mast,
                "lamp" | "lampPost" => Kind::Lantern,
                "flags" => Kind::Flags,
                "checkpoint" => Kind::Save,
                "span" => Kind::Bridge,
                _ => continue,
            };
            let span = m
                .properties
                .get("span")
                .and_then(|v| v.as_f64())
                .unwrap_or_default() as f32;
            population.push(Thing::new(kind, m.at, span));
        }
        if population.iter().filter(|v| v.tag == Kind::Gate).count() != 1
            || (population.iter().filter(|v| v.tag == Kind::Ember).count() as u64) < quota
        {
            return Err("Incomplete route".into());
        }
        Ok(Chapter {
            width,
            quota: quota as usize,
            spawn,
            sky,
            index,
            map,
            population,
        })
    }
}
pub struct Shelf {
    pub pilot: view::Mounted,
    pub props: view::Mounted,
    pub ground: view::Mounted,
    pub ocean: Basin,
    pub levels: Vec<Chapter>,
    pub sounds: String,
    pub glow: u32,
}
impl Shelf {
    pub fn load(source: &Source) -> Result<(Self, view::Artwork, fx::EffectGraph)> {
        let mut art = view::Artwork::new(SCREEN);
        let pilot = art.library(&source.read("pilot.xratlas")?, |n| source.read(n))?;
        let props = art.library(&source.read("props.xratlas")?, |n| source.read(n))?;
        let index = WorldIndex::decode(&source.read("dawn.xrworld")?)?;
        let atlas = index.atlas.as_deref().ok_or("No pier atlas")?;
        let ground = art.library(&index.atlas_bytes(|n| source.read(n))?, |n| source.read(n))?;
        let mut levels = vec![];
        for (i, key) in ["dawn", "rain", "beacon"].iter().enumerate() {
            levels.push(source.course(key, i, atlas, &mut art)?);
        }
        let (graph, _) =
            fx::EffectGraph::link(&source.read("currents.xrvfx")?, |k| source.read(k))?;
        let WaterSource::Shore(ocean) = Recipe::decode(&source.read("ocean.xrwater")?)?.source
        else {
            return Err("Expected a sea-level solver".into());
        };
        let body = pilot.rigs.get("hull").ok_or("Pilot skeleton missing")?;
        if body.joints.len() < 8 || body.motion.graph.states.is_empty() {
            return Err("Missing movement clips".into());
        }
        let glow = art.textures.len() as u32;
        let mut soft = Image::blank([128; 2])?;
        for y in 0..128 {
            for x in 0..128 {
                let d = ((x as f32 - 63.5).hypot(y as f32 - 63.5) / 64.).min(1.);
                let a = (1. - d).powi(3) * (1. + 2.1 * d);
                soft.put([x, y], [255, 255, 255, (a * 255.).round() as u8]);
            }
        }
        art.textures.push(soft);
        let sounds = source.sounds();
        Ok((
            Self {
                pilot,
                props,
                ground,
                ocean,
                levels,
                sounds,
                glow,
            },
            art,
            graph,
        ))
    }
}
