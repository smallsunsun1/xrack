//! Read the game project and generated view from immutable platform resources.
//! The view pack is installed before constructing any generated components.
use crate::{
    assets::{
        AssetDatabase,
        native::{Pack, Source},
    },
    game::{Game, RunningGame, project::Manifest},
};
use std::io;

/// One portable release. Only the requested map and referenced assets are
/// decoded. Project files are keyed by their original logical names.
pub struct GameFiles {
    files: Pack,
    manifest: Manifest,
}

impl GameFiles {
    pub fn open(source: Source) -> io::Result<Self> {
        let files = Pack::project(source)?;
        let manifest = Manifest::decode(files.project_file("game.json")?)?;
        Ok(Self { files, manifest })
    }

    pub fn level(&self, game: Game, requested: Option<&str>) -> io::Result<RunningGame> {
        let id = requested.unwrap_or(&self.manifest.entry);
        if !self.manifest.levels.iter().any(|v| v == id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown project level",
            ));
        }
        let name = format!("{id}.tmj");
        let map = game.load_embedded(
            self.files.project_file("game.json")?,
            &[(&name, self.files.project_file(&name)?)],
            Some(id),
        )?;
        game.start(map)
    }

    pub fn asset(&self, key: &str) -> io::Result<&[u8]> {
        let db = AssetDatabase::from_manifest(self.files.project_file("assets.json")?)?;
        let name = db
            .source(key)
            .and_then(|src| src.file.to_str())
            .ok_or_else(|| io::Error::other("Unknown asset"))?;
        self.files.project_file(name)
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
        self.files.project_file(name)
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
