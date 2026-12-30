//! Same external files under Bazel runfiles and in a portable build.
use crate::{art::*, course::Course, fx};
use runfiles::{Runfiles, rlocation};
use std::path::PathBuf;

enum Source {
    Folder(PathBuf),
    Files(Runfiles),
}
impl Source {
    fn open() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let folder = exe.with_file_name("reef-content");
        if folder.is_dir() {
            return Ok(Self::Folder(folder));
        }
        Runfiles::create()
            .map(Self::Files)
            .map_err(|e| format!("Missing reef-content beside the game ({e})"))
    }
    fn read(&self, name: &str) -> Result<Vec<u8>> {
        if name.starts_with('.')
            || name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return Err("Invalid course asset name".into());
        }
        let path = match self {
            Self::Folder(folder) => folder.join(name),
            Self::Files(files) => {
                let (root, _) = env!("XRACK_REEF_ROOT")
                    .rsplit_once('/')
                    .ok_or("Missing course path")?;
                let file = format!("{root}/{name}");
                rlocation!(files, file.as_str())
                    .ok_or_else(|| format!("Missing course file {name}"))?
            }
        };
        std::fs::read(&path).map_err(|e| format!("Cannot read {} ({e})", path.display()))
    }
}

pub struct Assets {
    pub course: Course,
    pub art: crate::view::Artwork,
    pub tiles: crate::view::Mounted,
    pub koi: crate::view::Mounted,
    pub graph: fx::EffectGraph,
}

impl Assets {
    pub fn load() -> Result<Self> {
        let data = Source::open()?;
        let index = WorldIndex::decode(&data.read("island.xrworld")?)?;
        let mut map = index.world()?;
        let mut store = index.mount(|name| data.read(name))?;
        map.stream(index.chunks.iter().map(|pair| pair.0), &mut store)?;
        let mut art = crate::view::Artwork::new(crate::course::SIZE);
        art.baked = index.load_light_map(|key| data.read(key))?;
        let atlas = index.atlas_bytes(|name| data.read(name))?;
        let tiles = art.library(&atlas, |name| data.read(name))?;
        let koi = art.library(&data.read("koi.xratlas")?, |name| data.read(name))?;
        let graph = fx::EffectGraph::decode(&data.read("current.xrvfx")?)?;
        Ok(Self {
            course: Course::new(index, map)?,
            art,
            tiles,
            koi,
            graph,
        })
    }
}
