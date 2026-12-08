use serde::Deserialize;
use std::path::{Path, PathBuf};
use xrack_assets::{
    MAX_ASSET_BYTES, decode_png, files::read_asset, validate_image_size, write_rgba_png,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Atlas {
    tile_width: u32,
    tile_height: u32,
    columns: u32,
    rows: u32,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    path: PathBuf,
    tiles: Vec<Tile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tile {
    frame: usize,
    x: u32,
    y: u32,
}

/// Copy selected PNG regions into a row-major tile atlas described by a JSON manifest.
pub fn pack_tile_atlas(manifest: &Path) -> Result<Vec<u8>, String> {
    let atlas: Atlas = serde_json::from_slice(&read_asset(manifest, "tile atlas manifest")?)
        .map_err(|error| format!("invalid tile atlas manifest: {error}"))?;
    let [width, height] = [
        atlas.tile_width.checked_mul(atlas.columns),
        atlas.tile_height.checked_mul(atlas.rows),
    ]
    .map(|side| side.ok_or("tile atlas dimensions are too large"));
    let [width, height] = [width?, height?];
    validate_image_size([width, height])?;
    if atlas.sources.len() > 32 {
        return Err("a tile atlas supports at most 32 source images".into());
    }
    let count: usize = atlas.sources.iter().map(|source| source.tiles.len()).sum();
    let columns = atlas.columns as usize;
    if !(1..=4096).contains(&count)
        || count.div_ceil(columns) != atlas.rows as usize
        || columns > count
    {
        return Err("tile atlas grid does not match its frame count".into());
    }
    let mut seen = vec![false; count];
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let root = manifest.parent().unwrap_or_else(|| Path::new("."));
    for source in atlas.sources {
        let path = root.join(source.path);
        let bitmap = read_asset(&path, "source atlas PNG")
            .and_then(|bytes| decode_png(&bytes))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        for tile in source.tiles {
            let Some(already_written) = seen.get_mut(tile.frame) else {
                return Err(format!("frame {} is outside the tile atlas", tile.frame));
            };
            if *already_written {
                return Err(format!("duplicate tile atlas frame {}", tile.frame));
            }
            *already_written = true;
            if tile.x.saturating_add(atlas.tile_width) > bitmap.size[0]
                || tile.y.saturating_add(atlas.tile_height) > bitmap.size[1]
            {
                return Err(format!(
                    "tile atlas frame {} is outside {}",
                    tile.frame,
                    path.display()
                ));
            }
            let dest_x = (tile.frame % columns) * atlas.tile_width as usize;
            let dest_y = (tile.frame / columns) * atlas.tile_height as usize;
            let stride = atlas.tile_width as usize * 4;
            for row in 0..atlas.tile_height as usize {
                let from =
                    ((tile.y as usize + row) * bitmap.size[0] as usize + tile.x as usize) * 4;
                let to = ((dest_y + row) * width as usize + dest_x) * 4;
                rgba[to..to + stride].copy_from_slice(&bitmap.rgba[from..from + stride]);
            }
        }
    }
    let mut png = Vec::new();
    write_rgba_png(&mut png, [width, height], &rgba)?;
    if png.len() as u64 > MAX_ASSET_BYTES {
        return Err("packed tile atlas exceeds the 16 MiB PNG asset limit".into());
    }
    Ok(png)
}
