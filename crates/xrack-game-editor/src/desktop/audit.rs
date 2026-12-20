//! Read-only project geometry report for build and review jobs. No user code
//! or editor viewport is initialized while scanning the maps.
use super::{invalid, levels};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::Path};
use xrack_game::{
    map::{MapFile, WorldMap},
    partition::{CELL_METERS, WorldPosition},
    scene::SceneTransform,
};

fn summarize(map: &WorldMap) -> io::Result<Value> {
    let frame = map.scene_frame()?;
    let poses = map.scene_matrices(|_| 0.)?;
    let mut cells = BTreeMap::new();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut depth = 0;
    let mut outside = Vec::new();
    let mut stale = Vec::new();
    let mut non_uniform = 0;
    let (w, h, k) = map.scene_units();
    let points: BTreeMap<_, _> = map.objects.iter().map(|p| (p.id, p)).collect();
    for (key, level) in map.hierarchy() {
        depth = depth.max(level + 1);
        let world = poses.world(key)?;
        let p = world.origin();
        let at = [p.x, p.y, p.z];
        let pos = WorldPosition::new([0, 0], at)?;
        *cells.entry(pos.cell).or_insert(0usize) += 1;
        if frame.objects.contains_key(&key) {
            let trs = SceneTransform::from_matrix(world)?;
            if (trs.scale_x - trs.scale_y).abs() > 1e-7 || (trs.scale_y - trs.scale_z).abs() > 1e-7
            {
                non_uniform += 1;
            }
            if !(0.0..w).contains(&(p.x * k + w / 2.)) || !(0.0..h).contains(&(p.z * k + h / 2.)) {
                outside.push(key);
            }
            if map.project_position(at) != points[&key].at {
                stale.push(key);
            }
        }
        for i in 0..3 {
            min[i] = min[i].min(at[i]);
            max[i] = max[i].max(at[i]);
        }
    }
    let bounds = (!points.is_empty()).then_some([min, max]);
    let cells: Vec<_> = cells
        .into_iter()
        .map(|(cell, count)| json!({"cell":cell,"objects":count}))
        .collect();
    Ok(json!({
        "objects":points.len(),"transforms_3d":frame.objects.len(),"non_uniform":non_uniform,
        "map_points":points.len()-frame.objects.len(),"hierarchy_depth":depth,
        "origin_bounds":bounds,"cells":cells,"outside_map":outside,"stale_anchors":stale
    }))
}

pub fn audit_scenes(path: &Path) -> io::Result<String> {
    let root = path.canonicalize()?;
    let mut scenes = BTreeMap::new();
    if root.is_file() {
        let name = root
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(|| invalid("Expected a scene file"))?;
        scenes.insert(
            name.to_owned(),
            summarize(&MapFile::new(&root).load(|_| Ok(()))?)?,
        );
    } else {
        if root.join("game.json").is_file() {
            return Err(invalid(
                "Game host documents have a game-specific schema. Select a Studio project or a .xrscene scene.",
            ));
        }
        let (catalog, _) = levels::read_catalog(&root)?;
        for (index, name) in catalog.names().iter().enumerate() {
            let file = levels::scene_path(&root, &catalog, index)?;
            let row = MapFile::new(file)
                .load(|_| Ok(()))
                .and_then(|map| summarize(&map))
                .map_err(|e| io::Error::new(e.kind(), format!("Scene {name}: {e}")))?;
            scenes.insert(name.to_owned(), row);
        }
    }
    Ok(serde_json::to_string_pretty(
        &json!({"schema":1,"cell_meters":CELL_METERS,"scenes":scenes}),
    )?)
}

/// Inspect a paged file without creating a world or decoding unrelated cells.
pub fn inspect_cells(scene: &Path, key: Option<[i64; 2]>) -> io::Result<String> {
    let mut archive = xrack_game::map::SceneArchive::open(scene)?;
    let mut cells = BTreeMap::new();
    for page in archive.pages() {
        let entry = cells.entry(page.cell).or_insert((0usize, 0usize, 0usize));
        entry.0 += page.count;
        entry.1 += 1;
        entry.2 += page.bytes();
    }
    let mut output = json!({"scene_objects":archive.object_count(),"scene_pages":archive.pages().len(),"cell_meters":CELL_METERS,"cell_count":cells.len()});
    if let Some(key) = key {
        let objects=archive.read_cell(key)?.into_iter().map(|o|json!({"id":o.id,"kind":o.kind,"parent":o.parent,"label":o.label,"local":o.local,"world":o.world})).collect::<Vec<_>>();
        output["cell"] = json!(key);
        let (_, pages, bytes) = cells.get(&key).copied().unwrap_or_default();
        output["read_pages"] = json!(pages);
        output["page_bytes"] = json!(bytes);
        output["objects"] = json!(objects);
    } else {
        output["cells"]=json!(cells.into_iter().map(|(cell,(objects,pages,bytes))|json!({"cell":cell,"objects":objects,"pages":pages,"bytes":bytes})).collect::<Vec<_>>());
    }
    Ok(serde_json::to_string_pretty(&output)?)
}
