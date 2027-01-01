//! Read the game project and generated view from immutable platform resources.
//! The view pack is installed before constructing any generated components.
use crate::{
    assets::{
        AssetDatabase,
        project::{BundleReader, ProjectArchive, Source},
    },
    game::{Game, RunningGame, map::WorldMap, project::Manifest},
};
use std::{io, path::Path, sync::OnceLock};

/// One portable release. Only the requested map and referenced assets are
/// decoded. Project files are keyed by their original logical names.
pub struct GameFiles {
    files: ProjectArchive,
    manifest: Manifest,
    assets: OnceLock<io::Result<AssetDatabase>>,
}

impl GameFiles {
    pub fn open(source: Source) -> io::Result<Self> {
        let files = ProjectArchive::open(source)?;
        let manifest = Manifest::read_from(|name, limit| files.file(name, limit))?;
        Ok(Self {
            files,
            manifest,
            assets: OnceLock::new(),
        })
    }

    /// Resolve the map without starting a window, a game loop or a script host.
    pub fn map(&self, game: &Game, requested: Option<&str>) -> io::Result<WorldMap> {
        game.load_from(&self.manifest, requested, |name, limit| {
            self.files.file(name, limit)
        })
    }

    pub fn level(&self, game: Game, requested: Option<&str>) -> io::Result<RunningGame> {
        let map = self.map(&game, requested)?;
        game.start(map)
    }

    /// Resolve one map directly from a cooked release, including a delta
    /// over a previously installed project. No staging directory is needed.
    pub fn cooked_map(
        game: &Game,
        bundle: &Path,
        base: Option<&Path>,
        requested: Option<&str>,
    ) -> io::Result<WorldMap> {
        let files = BundleReader::open(bundle, base)?;
        let read = |name: &str, limit| files.read(name, limit);
        let manifest = Manifest::read_from(read)?;
        game.load_from(&manifest, requested, read)
    }

    pub fn asset(&self, key: &str) -> io::Result<&[u8]> {
        let db = self
            .assets
            .get_or_init(|| {
                let data = self
                    .files
                    .file("assets.json", crate::assets::MAX_ASSET_BYTES as usize)?;
                AssetDatabase::from_manifest(data)
            })
            .as_ref()
            .map_err(|e| io::Error::new(e.kind(), e.to_string()))?;
        let name = db
            .source(key)
            .and_then(|src| src.file.to_str())
            .ok_or_else(|| io::Error::other("Unknown asset"))?;
        self.file(name)
    }

    /// Browser hosts do not have system font access. Studio writes the
    /// selected faces in fallback order, together with separate notices.
    pub fn web_fonts(&self) -> io::Result<Vec<(Vec<u8>, u32)>> {
        let mut result = Vec::new();
        for index in 0..8 {
            match self.file(&format!("xrack/fonts/{index}")) {
                Ok(data) => result.push((data.to_vec(), 0)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error) => return Err(error),
            }
        }
        Ok(result)
    }

    pub fn file(&self, name: &str) -> io::Result<&[u8]> {
        self.files.file(name, usize::MAX)
    }
}

#[cfg(target_os = "ios")]
pub fn ios() -> io::Result<(Source, GameFiles)> {
    let root = std::env::current_exe()?.with_file_name("content");
    let open = |name: &str| Source::file(std::fs::File::open(root.join(name))?);
    Ok((open("xrack_ui.xra")?, GameFiles::open(open("world.xra")?)?))
}

#[cfg(target_os = "android")]
pub fn android(app: &crate::platform::AndroidApp) -> io::Result<(Source, GameFiles)> {
    use std::{ffi::CStr, fs::File, os::unix::fs::FileExt};
    let open = |name: &'static CStr| -> io::Result<Source> {
        let missing = || {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("Missing Android resource {name:?}"),
            )
        };
        let asset = app.asset_manager().open(name).ok_or_else(missing)?;
        if let Ok(region) = asset.open_file_descriptor() {
            let file = File::from(region.fd);
            let base = region.offset as u64;
            return Ok(Source::new(region.size as u64, move |offset, len| {
                let start = base
                    .checked_add(offset)
                    .ok_or_else(|| io::Error::other("Invalid Android resource offset"))?;
                let mut data = Vec::new();
                data.try_reserve_exact(len).map_err(io::Error::other)?;
                data.resize(len, 0);
                file.read_exact_at(&mut data, start)?;
                Ok(data)
            }));
        }
        // Compressed APK entries have no file descriptor. Reopen a local
        // AAsset on the calling thread instead of sharing a seek position.
        let len = asset.length() as u64;
        let app = app.clone();
        Ok(Source::reopen(len, move || {
            app.asset_manager().open(name).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Missing Android game archive")
            })
        }))
    };
    Ok((
        open(c"content/xrack_ui.xra")?,
        GameFiles::open(open(c"content/world.xra")?)?,
    ))
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web {
    use super::*;
    use wasm_bindgen::prelude::*;

    // Store immutable blocks outside the WebAssembly heap. The generated
    // view's synchronous lookups copy the requested range only. A failed
    // download is never installed, even if a later fetch succeeds.
    #[wasm_bindgen(inline_js = r#"
const blocks = new Map();
const size = 4 * 1024 * 1024;
export async function loadArchive(name) {
    const url = new URL("content/" + name, document.baseURI);
    if (!blocks.has(url.href)) {
        const task = (async () => {
            const response = await fetch(url);
            if (!response.ok || !response.body) throw new Error("Cannot load " + name + " (" + response.status + ")");
            const reader = response.body.getReader();
            const pages = [];
            let used = 0;
            for (;;) {
                const {value, done} = await reader.read();
                if (done) break;
                let pos = 0;
                while (pos < value.length) {
                    const start = used % size;
                    if (!start) pages.push(new Uint8Array(size));
                    const n = Math.min(value.length - pos, size - start);
                    pages[pages.length-1].set(value.subarray(pos, pos+n), start);
                    pos += n;
                    used += n;
                    if (!Number.isSafeInteger(used)) throw new Error("Invalid archive length");
                }
            }
            if (used % size) pages[pages.length-1] = pages[pages.length-1].slice(0, used % size);
            return {used,pages};
        })();
        const entry = {task};
        blocks.set(url.href, entry);
        task.then(result => Object.assign(entry,result), () => blocks.delete(url.href));
    }
    return (await blocks.get(url.href).task).used;
}
export function readArchive(name,offset,bytes) {
    const found = blocks.get(new URL("content/" + name, document.baseURI).href);
    if (!found || !found.pages || offset < 0 || offset + bytes.length > found.used)
        throw new Error("Missing game resource " + name);
    let pos = 0;
    while (pos < bytes.length) {
        const start = offset % size;
        const count = Math.min(bytes.length-pos, size-start);
        bytes.set(found.pages[Math.floor(offset/size)].subarray(start,start+count),pos);
        offset += count;
        pos += count;
    }
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch,js_name=loadArchive)]
        async fn load_archive(name: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch,js_name=readArchive)]
        fn read_archive(name: &str, offset: f64, bytes: &mut [u8]) -> Result<(), JsValue>;
    }

    async fn open(name: &'static str) -> Result<Source, JsValue> {
        let length = load_archive(name)
            .await?
            .as_f64()
            .ok_or_else(|| JsValue::from_str("Invalid archive length"))?;
        Ok(Source::new(length as u64, move |offset, len| {
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(len)
                .map_err(|_| io::Error::other("Resource exceeds browser memory"))?;
            bytes.resize(len, 0);
            read_archive(name, offset as f64, &mut bytes)
                .map_err(|_| io::Error::other("Invalid browser resource range"))?;
            Ok(bytes)
        }))
    }

    pub async fn browser() -> Result<(Source, GameFiles), JsValue> {
        let game = GameFiles::open(open("world.xra").await?)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok((open("xrack_ui.xra").await?, game))
    }
}
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web::browser;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::{native::Writer, project::CookIndex};
    use std::{collections::BTreeSet, fs};

    #[test]
    fn identical_maps_from_directories_archives_and_partial_bundles() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("xrack-world-{}", std::process::id()));
        fs::create_dir(&root)?;
        let north = WorldMap::new([4, 5], [16, 16])?;
        let south = WorldMap::new([7, 9], [24, 24])?;
        let game = Game::new("trial")?;
        let manifest =
            br#"{"version":1,"game":"trial","entry":"north","levels":["south","north"]}"#;
        let archive = root.join("world.xra");
        let mut writer = Writer::create(&archive, |_| Err("no view resources".into()))?;
        let mut table = AssetDatabase::default();
        table.register("tile", "art/tile.bin".into(), BTreeSet::new())?;
        let mut documents = AssetDatabase::default();
        fs::create_dir(root.join("art"))?;
        for (name, bytes) in [
            ("game.json", manifest.to_vec()),
            ("south.tmj", south.to_tiled()?),
            ("north.tmj", north.to_tiled()?),
            ("art/tile.bin", vec![1, 2, 3]),
            ("assets.json", table.manifest()?),
        ] {
            fs::write(root.join(name), &bytes)?;
            writer.project_file(name, bytes.as_slice())?;
            documents.register(name, name.into(), BTreeSet::new())?;
        }
        writer.finish()?;
        let files = GameFiles::open(Source::file(fs::File::open(&archive)?)?)?;
        let full = root.join("release");
        let base = root.join("installed");
        let index = CookIndex::build(&documents, &root, "desktop")?;
        index.publish(&root, None, &full)?;
        CookIndex::install(&full, None, &base)?;
        for (id, expected) in [(None, &north), (Some("south"), &south)] {
            assert_eq!(&game.load(&root, id)?, expected);
            assert_eq!(&files.map(&game, id)?, expected);
            assert_eq!(&GameFiles::cooked_map(&game, &full, None, id)?, expected);
        }
        assert!(files.map(&game, Some("elsewhere")).is_err());
        assert!(files.map(&Game::new("other")?, None).is_err());
        assert!(files.assets.get().is_none());
        assert_eq!(files.asset("tile")?, [1, 2, 3]);
        assert!(files.assets.get().is_some());
        assert!(std::ptr::eq(files.asset("tile")?, files.asset("tile")?));
        let patch = root.join("patch");
        fs::write(root.join("north.tmj"), south.to_tiled()?)?;
        let target = CookIndex::build(&documents, &root, "desktop")?;
        assert_eq!(target.publish(&root, Some(&index), &patch)?, 1);
        assert_eq!(
            GameFiles::cooked_map(&game, &patch, Some(&base), None)?,
            south
        );
        assert!(GameFiles::cooked_map(&game, &patch, None, None).is_err());
        fs::write(base.join("south.tmj"), b"corrupt")?;
        assert!(GameFiles::cooked_map(&game, &patch, Some(&base), Some("south")).is_err());
        assert_eq!(
            GameFiles::cooked_map(&game, &patch, Some(&base), None)?,
            south
        );
        drop(files);
        fs::remove_dir_all(&root)
    }
}
