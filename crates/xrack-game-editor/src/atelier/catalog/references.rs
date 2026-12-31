//! Read only authoring metadata. Image planes, audio, geometry, light pages
//! and simulation states are leaves even when they are several GB each.
use super::*;
use crate::atelier::{material::Surface, read};
use serde::Deserialize;
use xrack_game::{stage2d, vfx};

#[derive(Deserialize)]
struct Sprite {
    source: String,
    recipe: Recipe,
}
#[derive(Deserialize)]
struct Recipe {
    #[serde(default)]
    layers: BTreeMap<String, SurfaceLink>,
}
#[derive(Deserialize)]
struct SurfaceLink {
    material_file: Option<String>,
    material: Option<Surface>,
}
#[derive(Deserialize)]
struct Atlas {
    pages: Vec<xrack_game::art2d::SheetPage>,
}
#[derive(Deserialize)]
struct World {
    chunks: Vec<(serde::de::IgnoredAny, String)>,
    atlas: Option<String>,
    light_map: Option<String>,
    #[serde(default)]
    irradiance: Vec<Page>,
}
#[derive(Deserialize)]
struct Page {
    file: String,
}
#[derive(Deserialize)]
struct Graph {
    #[serde(default)]
    imports: BTreeMap<String, String>,
    #[serde(default)]
    emitters: Vec<Outputs>,
    #[serde(default)]
    templates: BTreeMap<String, Outputs>,
}
#[derive(Deserialize)]
struct Outputs {
    #[serde(default)]
    outputs: Vec<vfx::Output>,
}
#[derive(Deserialize, Default)]
struct Map {
    source: Option<String>,
    image: Option<String>,
    template: Option<String>,
    #[serde(default)]
    tilesets: Vec<Map>,
    #[serde(default)]
    layers: Vec<Map>,
    #[serde(default)]
    tiles: Vec<Map>,
    #[serde(default)]
    objects: Vec<Map>,
    #[serde(default)]
    properties: Vec<Property>,
    tileset: Option<Box<Map>>,
    object: Option<Box<Map>>,
}
#[derive(Deserialize)]
struct Property {
    r#type: Option<String>,
    value: serde_json::Value,
}
impl Map {
    fn links(self, out: &mut BTreeSet<String>) {
        out.extend(self.source);
        out.extend(self.image);
        out.extend(self.template);
        for child in self
            .tilesets
            .into_iter()
            .chain(self.layers)
            .chain(self.tiles)
            .chain(self.objects)
            .chain(self.tileset.into_iter().map(|v| *v))
            .chain(self.object.into_iter().map(|v| *v))
        {
            child.links(out);
        }
        for prop in self.properties {
            if prop.r#type.as_deref() == Some("file")
                && let Some(file) = prop.value.as_str()
                && !file.is_empty()
            {
                out.insert(file.into());
            }
        }
    }
}
fn surface(out: &mut BTreeSet<String>, v: Surface) {
    out.extend(
        [v.normal, v.opacity, v.packed, v.emission]
            .into_iter()
            .flatten(),
    );
}
fn parse<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T> {
    serde_json::from_slice(data).map_err(|e| e.to_string())
}

/// Tiled also uses the generic JSON extension. Classify the header without
/// following arbitrary "image" properties in unrelated JSON documents.
pub(super) fn classify(path: &Path, ext: String, bytes: u64) -> String {
    if ext != "json" || bytes > 64 << 20 {
        return ext;
    }
    #[derive(Deserialize)]
    struct Header {
        r#type: Option<String>,
        tiledversion: Option<serde::de::IgnoredAny>,
        tilesets: Option<serde::de::IgnoredAny>,
    }
    let Ok(raw) = read(path, 64 << 20) else {
        return ext;
    };
    let Ok(head) = parse::<Header>(&raw) else {
        return ext;
    };
    match head.r#type.as_deref() {
        Some("map") if head.tilesets.is_some() || head.tiledversion.is_some() => "tmj".into(),
        Some("tileset") if head.tiledversion.is_some() => "tsj".into(),
        Some("template") if head.tiledversion.is_some() => "tj".into(),
        _ => ext,
    }
}
pub(super) fn manifest(ext: &str) -> bool {
    matches!(
        ext,
        "xrstage"
            | "xrskill"
            | "xrsprite"
            | "xratlas"
            | "xrworld"
            | "xrvfx"
            | "xreffect"
            | "xrvfxlib"
            | "xrspec"
            | "xrsim"
            | "xrm2d"
            | "tmj"
            | "tsj"
            | "tmx"
            | "tsx"
            | "tx"
            | "tj"
            | "gltf"
    )
}
pub(super) fn discover(path: &Path, extension: &str, bytes: u64) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    if !manifest(extension) {
        return Ok(out);
    }
    if bytes > 64 << 20 {
        return Err("Manifest exceeds the 64 MiB indexing budget".into());
    }
    let raw = if matches!(extension, "tmx" | "tsx" | "tx") {
        xrack_resources::normalize_tiled_xml(path)?.into_bytes()
    } else {
        read(path, 64 << 20)?
    };
    match extension {
        "xrstage" => out.extend(
            stage2d::Scene::decode(&raw)?
                .files()
                .into_iter()
                .map(str::to_owned),
        ),
        "xrskill" => out.extend(
            stage2d::Skill::decode(&raw)?
                .files()
                .into_iter()
                .map(str::to_owned),
        ),
        "xrsprite" => {
            let file: Sprite = parse(&raw)?;
            out.insert(file.source);
            for layer in file.recipe.layers.into_values() {
                out.extend(layer.material_file);
                if let Some(v) = layer.material {
                    surface(&mut out, v);
                }
            }
        }
        "xrm2d" => surface(&mut out, parse(&raw)?),
        "xratlas" => out.extend(parse::<Atlas>(&raw)?.pages.into_iter().map(|p| p.file)),
        "xrworld" => {
            let world: World = parse(&raw)?;
            out.extend(world.chunks.into_iter().map(|(_, file)| file));
            out.extend(world.atlas);
            out.extend(world.light_map);
            out.extend(world.irradiance.into_iter().map(|s| s.file));
        }
        "xrsim" => {
            let a = vfx::Archive::header(&raw)?;
            out.insert(a.specification);
            out.extend(a.ticks.into_values());
        }
        "xrvfx" | "xreffect" | "xrspec" | "xrvfxlib" => {
            let g: Graph = parse(&raw)?;
            out.extend(g.imports.into_values());
            for emitter in g.emitters.into_iter().chain(g.templates.into_values()) {
                for output in emitter.outputs {
                    match output {
                        vfx::Output::Sprite {
                            sheet: Some(sheet), ..
                        } => {
                            out.insert(sheet.image);
                        }
                        vfx::Output::Mesh { asset } => {
                            out.insert(asset);
                        }
                        _ => {}
                    }
                }
            }
        }
        "tmj" | "tsj" | "tmx" | "tsx" | "tx" | "tj" => parse::<Map>(&raw)?.links(&mut out),
        "gltf" => {
            let doc: serde_json::Value = parse(&raw)?;
            for section in ["buffers", "images"] {
                for asset in doc[section].as_array().into_iter().flatten() {
                    if let Some(name) = asset["uri"].as_str()
                        && !name.starts_with("data:")
                    {
                        out.insert(name.into());
                    }
                }
            }
        }
        _ => {}
    }
    Ok(out)
}
