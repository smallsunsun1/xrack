//! Shared scene presentation for the editor and portable game hosts.
use std::{collections::BTreeMap, io};
use xrack_game::{
    foliage::{Ground, Plant, Species, mesh},
    map::WorldMap,
    terrain::Surface,
};
use xrack_runtime::{InstanceTable3D, MeshAsset3D, scene3d::MAX_MESH_INSTANCES};

fn soil_color(material: Surface) -> [f32; 3] {
    match material {
        Surface::Grass => [42., 73., 65.],
        Surface::Water => [17., 68., 104.],
        Surface::Bridge => [157., 128., 74.],
        Surface::Road => [100., 143., 137.],
        Surface::Earth => [69., 83., 87.],
        Surface::Rock => [46., 57., 68.],
    }
}
#[cfg(feature = "desktop")]
pub(crate) fn texture_patch(t: &xrack_game::terrain::Terrain, patch: [usize; 4]) -> Vec<u8> {
    let [x, z, u, v] = patch;
    let step = xrack_game::partition::scenery::TEXELS;
    terrain_pixels(t, patch, [(u - x) * step, (v - z) * step])
}
pub(crate) fn terrain_pixels(
    t: &xrack_game::terrain::Terrain,
    [x0, z0, x1, z1]: [usize; 4],
    [width, height]: [usize; 2],
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(width * height * 4);
    let noise = |x: usize, z: usize| {
        let mut seed = (x as u32).wrapping_mul(0x7feb352d) ^ (z as u32).wrapping_mul(0x846ca68b);
        seed = (seed ^ (seed >> 16)).wrapping_mul(0x85ebca6b);
        (seed >> 24) as f32 / 255. - 0.5
    };
    let coords = |i: usize, a: usize, b: usize, size: usize| {
        let q = (i * 2 + 1) * (b - a);
        (a + i * (b - a) / size, a * 8 + q * 4 / size)
    };
    for j in 0..height {
        for i in 0..width {
            let (col, x) = coords(i, x0, x1, width);
            let (row, z) = coords(j, z0, z1, height);
            let material = t.surfaces()[row * t.size()[0] + col];
            let color = t
                .paint_color(row * t.size()[0] + col, soil_color)
                .unwrap_or_else(|| soil_color(material));
            let px = x + if (z / 22).is_multiple_of(2) { 17 } else { 0 };
            let tile = if matches!(material, Surface::Earth | Surface::Rock) {
                if px % 34 == 0 || z % 22 == 0 {
                    -0.23
                } else {
                    0.19 * noise(px / 34, z / 22)
                }
            } else {
                0.13 * noise(col, row)
            };
            let light = 1. + tile + 0.11 * noise(x, z) + 0.08 * noise(x / 4, z / 4);
            bytes.extend(color.map(|v| (light * v) as u8));
            bytes.push(255);
        }
    }
    bytes
}
pub fn terrain_mesh(map: &WorldMap) -> io::Result<MeshAsset3D> {
    let Some(t) = map.scene.terrain.as_ref() else {
        return Ok(Default::default());
    };
    #[cfg(not(target_arch = "wasm32"))]
    if map.scene.scenery.is_some() {
        return Ok(Default::default());
    }
    let [cols, rows] = t.size();
    let size = [cols, rows].map(|v| (v * 8).min(1024));
    let pixels = terrain_pixels(t, [0, 0, cols, rows], size);
    t.textured_mesh(size.map(|n| n as u32), pixels)
}
pub(crate) type Rows = BTreeMap<(Species, bool), Vec<[[f32; 4]; 5]>>;

pub(crate) struct Placement {
    pub(crate) ground_pos: [u32; 2],
    pub(crate) kind: Species,
    pub(crate) size: u8,
    pub(crate) turn: u16,
    pub(crate) cluster: Option<[u8; 2]>,
}
impl Placement {
    pub(crate) fn push(self, rows: &mut Rows, ground: Ground<'_>, scale: f64, simple: bool) {
        let Self {
            ground_pos,
            kind,
            size,
            turn,
            cluster,
        } = self;
        let [x, z] = std::array::from_fn(|i| {
            ((f64::from(ground_pos[i]) - f64::from(ground.extent[i]) * 0.5) / scale) as f32
        });
        let y = ground.height(ground_pos) as f32;
        let diameter = kind.spacing() as f32 * f32::from(size) / 100. / scale as f32;
        let [w, d] = cluster
            .unwrap_or_default()
            .map(|a| diameter + f32::from(a) / scale as f32);
        let (s, c) = (f32::from(turn) * std::f32::consts::TAU / 65536.).sin_cos();
        let variation = 0.76 + f32::from(turn % 121) / 520.;
        rows.entry((kind, simple)).or_default().push([
            [c * w, 0., s * d, x],
            [0., diameter, 0., y],
            [-s * w, 0., c * d, z],
            [variation, variation, variation, 1.],
            [0.; 4],
        ]);
    }
}

pub(crate) fn build_batches(
    batches: Rows,
    overrides: &BTreeMap<Species, MeshAsset3D>,
    meshes: &mut BTreeMap<(Species, bool), MeshAsset3D>,
) -> io::Result<Vec<(MeshAsset3D, InstanceTable3D)>> {
    let mut forest = Vec::new();
    for (group, mut instances) in batches {
        let model = if !group.1
            && let Some(custom) = overrides.get(&group.0)
        {
            // Normalize imported pivots and dimensions once per batch.
            // Rotate the offset by each placement's basis before translation.
            let bounds = custom.bounds();
            if !bounds.valid() {
                return Err(io::Error::other("Foliage model has no visible geometry"));
            }
            let size = bounds.size();
            let unit = (size.x.max(size.y).max(size.z) as f32).max(1e-4);
            let center = bounds.center();
            let pivot = [center.x as f32, bounds.min().y as f32, center.z as f32];
            for matrix in &mut instances {
                for row in &mut matrix[..3] {
                    for axis in 0..3 {
                        row[axis] /= unit;
                        row[3] -= pivot[axis] * row[axis];
                    }
                }
            }
            custom
        } else {
            if let std::collections::btree_map::Entry::Vacant(entry) = meshes.entry(group) {
                entry.insert(mesh::model(group.0, group.1)?);
            }
            &meshes[&group]
        };
        for part in instances.chunks(MAX_MESH_INSTANCES) {
            let table = InstanceTable3D::from_rows(part.iter().copied())
                .ok_or_else(|| io::Error::other("Instance transform out of range"))?;
            forest.push((model.clone(), table));
        }
    }

    Ok(forest)
}

/// Use the same pivots, terrain elevations and instance transforms as Studio.
pub fn foliage(
    map: &WorldMap,
    assets: &crate::assets::Assets,
) -> io::Result<Vec<(MeshAsset3D, InstanceTable3D)>> {
    let mut batches = Rows::new();
    let scale = map.scene_units().2;
    let ground = Ground {
        extent: map
            .extent()
            .ok_or_else(|| io::Error::other("Missing ground extent"))?,
        terrain: map.scene.terrain.as_ref(),
    };
    for &Plant(ground_pos, kind, size, turn) in map.scene.foliage.plants().unwrap_or_default() {
        Placement {
            ground_pos,
            kind,
            size,
            turn,
            cluster: None,
        }
        .push(&mut batches, ground, scale, false);
    }
    let overrides = map
        .scene
        .foliage_meshes
        .iter()
        .filter_map(|(&kind, key)| assets.meshes.get(key).map(|m| (kind, m.clone())))
        .collect();
    build_batches(batches, &overrides, &mut BTreeMap::new())
}

pub fn ground_scale(map: &WorldMap) -> [f64; 2] {
    let (width, depth, unit) = map.scene_units();
    map.scene.terrain.as_ref().map_or([1., 1.], |t| {
        let [x, z] = t.size().map(|n| n as f64 * t.spacing());
        [width / unit / x, depth / unit / z]
    })
}

/// A touch arrives at the projected floor. Intersect the orthographic camera
/// ray with the original height field, independently of render tile detail.
pub fn pick_ground(map: &WorldMap, [x, z]: [f64; 2], side: bool) -> io::Result<[f64; 2]> {
    let Some(t) = map.scene.terrain.as_ref() else {
        return Ok([x, z]);
    };
    let [sx, sz] = ground_scale(map);
    let point = |height: f64| {
        let shift = height * 14. / 48.;
        [
            (x + if side { shift } else { 0. }) / sx,
            height,
            (z + if side { 0. } else { shift }) / sz,
        ]
    };
    let [a, _, b] = t
        .intersect_segment(point(48.), point(-200.))
        .ok_or_else(|| io::Error::other("Tap the terrain"))?;
    Ok([a * sx, b * sz])
}

/// Resolve a camera ray against the same terrain used to draw the level.
pub fn pick_view_ground(
    map: &WorldMap,
    rig: xrack_game::view::OrbitRig,
    screen: [f64; 2],
) -> io::Result<[f64; 2]> {
    let Some(terrain) = map.scene.terrain.as_ref() else {
        return rig
            .intersect_plane(screen, 0.)
            .ok_or_else(|| io::Error::other("Click the ground"));
    };
    let (origin, ray) = rig.ray(screen);
    let [sx, sz] = ground_scale(map);
    let at = |depth: f64| {
        [
            (origin[0] + ray[0] * depth) / sx,
            origin[1] + ray[1] * depth,
            (origin[2] + ray[2] * depth) / sz,
        ]
    };
    let [x, _, z] = terrain
        .intersect_segment(at(0.01), at(1000.))
        .ok_or_else(|| io::Error::other("Click the terrain"))?;
    Ok([x * sx, z * sz])
}
