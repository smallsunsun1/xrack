//! Rigid proxy baking. Source geometry is in mesh space, instance positions
//! are in cell space, and the final mesh is relative to its own local pivot.
use super::*;
use crate::content::geometry::{Geometry, Vertex};

#[derive(Clone, Debug)]
pub struct BakeMaterial {
    /// Linear base color, multiplied by optional linear RGBA and row tint.
    pub albedo: [u8; 3],
    pub texture: Option<Blob>,
}
#[derive(Clone, Copy, Debug)]
pub struct MergeLevel {
    pub bins: u16,
    /// Source LOD, clamped to the last complete level of each input.
    pub source_lod: usize,
}
#[derive(Clone, Debug)]
pub struct MergeSettings {
    pub first_asset: u32,
    /// Square, power-of-two tile including a one-pixel border.
    pub tile_edge: u32,
    pub materials: BTreeMap<u32, BakeMaterial>,
    pub medium: MergeLevel,
    pub far: MergeLevel,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergedProxy {
    pub geometry: Blob,
    pub atlas: Blob,
    pub sources: usize,
    pub triangles: usize,
    pub tiles: usize,
}
pub(super) struct Baker<'a> {
    settings: &'a MergeSettings,
    snapshot: &'a Snapshot,
    next: u32,
    pub clustered: bool,
    pub dag: bool,
    pub assets: BTreeMap<u32, MergedProxy>,
}
impl<'a> Baker<'a> {
    pub fn new(snapshot: &'a Snapshot, settings: &'a MergeSettings) -> io::Result<Self> {
        if settings.materials.is_empty()
            || settings.first_asset == 0
            || !settings.tile_edge.is_power_of_two()
            || !(4..=256).contains(&settings.tile_edge)
            || !(1..=128).contains(&settings.medium.bins)
            || !(1..=settings.medium.bins).contains(&settings.far.bins)
        {
            return Err(bad("invalid merge layer settings"));
        }
        for &key in settings.materials.keys() {
            if !snapshot.is_geometry(key) {
                return Err(bad("merge needs bound rigid geometry"));
            }
        }
        Ok(Self {
            settings,
            snapshot,
            next: settings.first_asset,
            clustered: false,
            dag: false,
            assets: BTreeMap::new(),
        })
    }
    pub fn merge(&mut self, rows: &[Object], layer: &Layer, far: bool) -> io::Result<Vec<Object>> {
        let level = if far {
            self.settings.far
        } else {
            self.settings.medium
        };
        let mut instances = vec![];
        let mut groups = BTreeMap::<_, Vec<&Object>>::new();
        for row in rows {
            if self.settings.materials.contains_key(&row.asset) {
                let bin = |v: f64| (v / CELL_METERS * f64::from(level.bins)).floor() as u16;
                groups
                    .entry((row.layers, bin(row.position[0]), bin(row.position[2])))
                    .or_default()
                    .push(row);
            } else {
                instances.push(row.clone());
            }
        }
        let mut out = group(&instances, layer);
        for group in groups.values() {
            let key = self.next;
            self.next = key
                .checked_add(1)
                .ok_or_else(|| bad("proxy namespace exhausted"))?;
            if self.snapshot.asset(key).is_some() {
                return Err(bad("proxy key conflicts with an authored asset"));
            }
            let (placement, asset) = self.bake_mesh(group, key, level.source_lod)?;
            self.assets.insert(key, asset);
            out.push(placement);
        }
        out.sort_unstable_by_key(|o| o.id);
        Ok(out)
    }
    fn bake_mesh(
        &self,
        rows: &[&Object],
        key: u32,
        lod: usize,
    ) -> io::Result<(Object, MergedProxy)> {
        let first = rows.first().ok_or_else(|| bad("empty merge group"))?;
        let pivot = std::array::from_fn(|axis| {
            rows.iter().map(|p| p.position[axis]).sum::<f64>() / rows.len() as f64
        });
        let mut placement = Object::new(first.id, key, pivot);
        placement.layers = first.layers;
        let cache = self.snapshot.cache();
        let mut slots = BTreeMap::new();
        for row in rows {
            let index = slots.len();
            slots.entry((row.asset, row.tint)).or_insert(index);
        }
        let side = (slots.len() as f64).sqrt().ceil() as usize;
        let side = side.next_power_of_two();
        let edge = self.settings.tile_edge as usize;
        let width = side * edge;
        if width > 1024 {
            return Err(bad("split oversized proxy atlas"));
        }
        let mut atlas = vec![255; 4 * width * width];
        let mut vertices = Vec::new();
        let mut loaded = BTreeMap::new();
        for (&(asset, tint), &index) in &slots {
            let material = &self.settings.materials[&asset];
            let raw = material
                .texture
                .as_ref()
                .map(|p| cache.read(p))
                .transpose()?;
            let texture = raw.as_deref().map(Texture::decode).transpose()?;
            if texture.as_ref().is_some_and(|tex| {
                tex.levels[0]
                    .1
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 255)
            }) {
                return Err(bad("transparent source cannot be baked as opaque"));
            }
            let start = [(index % side) * edge, (index / side) * edge];
            for y in 0..edge {
                for x in 0..edge {
                    let mut rgb = [255u8; 3];
                    if let Some(tex) = &texture {
                        let ([w, h], data) = tex.levels[0];
                        let pixel = |i: usize, n: u32| {
                            ((i.clamp(1, edge - 2) - 1) * (n as usize - 1) + (edge - 3) / 2)
                                / (edge - 3)
                        };
                        let at = 4 * (pixel(y, h) * w as usize + pixel(x, w));
                        rgb.copy_from_slice(&data[at..at + 3]);
                        if tex.format == PixelFormat::Bgra8 {
                            rgb.swap(0, 2);
                        }
                    }
                    let at = 4 * ((start[1] + y) * width + start[0] + x);
                    for k in 0..3 {
                        let value =
                            u32::from(rgb[k]) * u32::from(tint[k]) * u32::from(material.albedo[k]);
                        atlas[at + k] = ((value + 32512) / 65025) as u8;
                    }
                }
            }
        }
        for row in rows {
            let index = slots[&(row.asset, row.tint)];
            let transform = row.transform();
            let source = match loaded.entry(row.asset) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let id = self
                        .snapshot
                        .asset(row.asset)
                        .ok_or_else(|| bad("unbound mesh"))?;
                    let mesh = Geometry::decode(&cache.read(id)?)?;
                    e.insert(
                        mesh.load(cache, lod.min(mesh.levels() - 1), u64::MAX)?
                            .vertices,
                    )
                }
            };
            if source.len() + vertices.len() > 1_500_000 {
                return Err(bad("split oversized merged geometry"));
            }
            for v in source.iter() {
                use xrack_runtime::scene3d::{Point3D, Vector3D};
                let [x, y, z] = v.position.map(f64::from);
                let p = transform.map_point(Point3D::new(x, y, z));
                let position = std::array::from_fn(|i| ([p.x, p.y, p.z][i] - pivot[i]) as f32);
                let [x, y, z] = v.normal.map(f64::from);
                let n = transform
                    .map_normal(Vector3D::new(x, y, z))
                    .unwrap_or_default();
                let normal = [n.x, n.y, n.z].map(|v| v as f32);
                let tile = [index % side, index / side];
                if self.settings.materials[&row.asset].texture.is_some()
                    && v.uv.iter().any(|x| !(0.0..=1.0).contains(x))
                {
                    return Err(bad("textured proxies require normalized UVs"));
                }
                let uv = std::array::from_fn(|i| {
                    ((tile[i] * edge) as f32 + 1.5 + v.uv[i].clamp(0., 1.) * (edge - 3) as f32)
                        / width as f32
                });
                vertices.push(Vertex {
                    position,
                    normal,
                    uv,
                });
            }
        }
        let (mesh, geometry) = Geometry::compile(cache, "hlod-merge-v1", &vertices)?;
        let geometry = if self.dag {
            mesh.with_cluster_dag(cache)?.1
        } else if self.clustered {
            mesh.with_clusters(cache)?.1
        } else {
            geometry.blob
        };
        let atlas = cache.texture(
            "hlod-albedo-v1",
            PixelFormat::Rgba8,
            [width as u32; 2],
            &atlas,
        )?;
        Ok((
            placement,
            MergedProxy {
                geometry,
                atlas: atlas.blob,
                sources: rows.len(),
                triangles: vertices.len() / 3,
                tiles: slots.len(),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::SimulationTier;

    fn fixture(root: &Path) -> io::Result<(Snapshot, MergeSettings)> {
        let scene = Snapshot::open(root)?;
        let cache = scene.cache();
        let tri = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [position[0], position[1]],
        });
        let (_, mesh) = Geometry::compile(cache, "merge-test", &tri)?;
        let texture = cache.texture(
            "blue",
            PixelFormat::Bgra8,
            [2, 2],
            // The cooker takes RGBA source pixels even for BGRA output.
            &[0, 0, 255, 255].repeat(4),
        )?;
        let mut a = Object::new(PersistentId(3), 1, [4., 0., 8.]);
        a.scale = 2.;
        a.yaw = 90.;
        a.tint = [128, 255, 255];
        a.collision = Some([1.; 3]);
        let b = Object::new(PersistentId(8), 2, [8., 0., 8.]);
        let mut other = Object::new(PersistentId(10), 2, [8., 0., 8.]);
        other.layers = 2;
        let mut edit = scene.edit();
        edit.bind_geometry(1, mesh.blob.clone())?;
        edit.bind_geometry(2, mesh.blob)?;
        edit.set([0, 0], vec![other, b, a])?;
        let settings = MergeSettings {
            first_asset: 21,
            tile_edge: 8,
            medium: MergeLevel {
                bins: 2,
                source_lod: 0,
            },
            far: MergeLevel {
                bins: 1,
                source_lod: 1,
            },
            materials: [
                (
                    1,
                    BakeMaterial {
                        albedo: [255, 0, 0],
                        texture: None,
                    },
                ),
                (
                    2,
                    BakeMaterial {
                        albedo: [255; 3],
                        texture: Some(texture.blob),
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        Ok((edit.commit()?, settings))
    }
    #[test]
    fn merge_preserves_layers_transforms_color_and_reviewed_install() -> io::Result<()> {
        let root = crate::content::tests::Scratch::new();
        let (s, settings) = fixture(&root.0.join("source"))?;
        let empty = Layer::default();
        let h = Hlod::bake_merged(&s, &empty, &empty, &settings)?;
        assert_eq!(h.merged().len(), 4);
        let proxy = h.read(&s, [0, 0], SimulationTier::Reduced)?;
        assert_eq!(proxy.len(), 2);
        assert_eq!(
            (proxy[0].id, proxy[0].position, proxy[0].collision),
            (PersistentId(3), [6., 0., 8.], None)
        );
        assert_eq!(proxy[1].layers, 2);
        let block = &h.merged()[&proxy[0].asset];
        assert_eq!((block.sources, block.triangles, block.tiles), (2, 2, 2));
        let raw = s.cache.read(&block.atlas)?;
        let texture = Texture::decode(&raw)?;
        let ([width, _], pixels) = texture.levels[0];
        assert_eq!(&pixels[0..4], &[128, 0, 0, 255]);
        assert_eq!(&pixels[8 * 4..8 * 4 + 4], &[0, 0, 255, 255]);
        let mesh = Geometry::decode(&s.cache.read(&block.geometry)?)?;
        let vertices = mesh.load(&s.cache, 0, u64::MAX)?.vertices;
        assert!(
            vertices
                .iter()
                .any(|v| v.position == [-2., 0., -2.] && v.normal[0] > 0.999)
        );
        for v in vertices {
            let x = (v.uv[0] * width as f32) as usize;
            assert_eq!(x < 8, v.position[0] < 0.);
        }
        let again = Hlod::bake_merged(&s, &empty, &empty, &settings)?;
        assert_eq!(again.merged(), h.merged());
        let package = root.0.join("package");
        let out = root.0.join("installed");
        let review = s.publish_with_hlod("desktop", None, &package, &h)?;
        let installed = Snapshot::install(&package, &out, "desktop", &review)?;
        let imported = Hlod::open(&installed)?;
        assert_eq!(imported.merged(), h.merged());
        assert_eq!(
            imported.read(&installed, [0, 0], SimulationTier::Reduced)?,
            proxy
        );
        assert_eq!(installed.cache.read(&block.atlas)?, raw);
        let corrupt = root.0.join("corrupt");
        fs::write(
            package.join("objects").join(&block.atlas.hash),
            b"wrong digest",
        )?;
        assert!(Snapshot::install(&package, &corrupt, "desktop", &review).is_err());
        assert!(Snapshot::open(&corrupt)?.revision().is_none());
        Ok(())
    }
    #[test]
    fn broken_bake_does_not_replace_active_catalog() -> io::Result<()> {
        let root = crate::content::tests::Scratch::new();
        let (s, mut settings) = fixture(&root.0)?;
        let l = Layer::default();
        let old = Hlod::bake_merged(&s, &l, &l, &settings)?;
        settings.first_asset = 1;
        assert!(Hlod::bake_merged(&s, &l, &l, &settings).is_err());
        settings.first_asset = 42;
        let alpha = s
            .cache
            .texture("masked", PixelFormat::Rgba8, [1, 1], &[60, 0, 0, 1])?;
        settings.materials.get_mut(&1).unwrap().texture = Some(alpha.blob);
        assert!(Hlod::bake_merged(&s, &l, &l, &settings).is_err());
        assert_eq!(Hlod::open(&s)?.merged(), old.merged());
        Ok(())
    }
}
