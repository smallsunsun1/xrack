//! Caster extraction runs on posed triangles. Mesh edges are exact. Alpha
//! and painted cutouts use the same UVs and clip writers as hit testing.
use super::*;
use std::collections::BTreeSet;

pub(super) fn validate_silhouette(outlines: &[Contour]) -> Result<()> {
    require(
        outlines.len() <= 128 && outlines.iter().map(|p| p.vertices.len()).sum::<usize>() <= 4096,
        "Too many shadow vertices",
    )?;
    for p in outlines {
        p.validate()?;
        require(
            p.vertices.iter().flatten().all(|v| (0.0..=1.).contains(v)),
            "Shadow contour must use normalized coordinates",
        )?;
    }
    Ok(())
}

impl Frame {
    pub fn shadow_uv(&self, page: [u32; 2]) -> Vec<Contour> {
        self.silhouette
            .iter()
            .map(|contour| Contour {
                vertices: contour
                    .vertices
                    .iter()
                    .map(|p| self.uv(std::array::from_fn(|i| p[i] * self.size[i] as f32), page))
                    .collect(),
            })
            .collect()
    }
}

fn bounds(points: impl IntoIterator<Item = Point>) -> [Point; 2] {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for p in points {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    [lo, hi]
}
impl View<'_> {
    pub fn shadow_edges(&self) -> Result<Vec<Occluder>> {
        self.validate()?;
        let mut masks: BTreeMap<u32, Vec<&Draw>> = BTreeMap::new();
        let mut out = Vec::new();
        for index in order(self.items, self.sort)? {
            let d = &self.items[index];
            if let Clip::Write(id) = d.clip {
                masks.entry(id).or_default().push(d);
                continue;
            }
            let m = d.material;
            if m.cast == 0 || m.tint[3] <= m.cutoff || m.shadow_opacity <= 0. {
                continue;
            }
            let mut edge = |a: Point, b: Point| -> Result<()> {
                let (a, b) = (d.transform.map(a), d.transform.map(b));
                if len(sub(b, a)) > 1e-6 {
                    require(out.len() < 262144, "Too many posed shadow edges")?;
                    out.push(Occluder {
                        a,
                        b,
                        mask: m.cast,
                        opacity: m.shadow_opacity * m.tint[3].min(1.),
                    });
                }
                Ok(())
            };
            if m.shadow == ShadowSource::Mesh && d.clip == Clip::None {
                let mut pairs = BTreeSet::new();
                for &[a, b, c] in d.mesh.indices.as_chunks::<3>().0 {
                    for (i, j) in [(a, b), (b, c), (c, a)] {
                        let pair = (i.min(j), i.max(j));
                        if !pairs.remove(&pair) {
                            pairs.insert(pair);
                        }
                    }
                }
                for (i, j) in pairs {
                    edge(d.mesh.points[i as usize], d.mesh.points[j as usize])?;
                }
                continue;
            }
            require(
                m.shadow != ShadowSource::Outline || !d.silhouette.is_empty(),
                "Paint a shadow outline before enabling outline casting",
            )?;
            let Some(inverse) = d.transform.inverse() else {
                continue;
            };
            let [lo, hi] = bounds(d.mesh.points.iter().copied());
            let dim = sub(hi, lo);
            if dim.iter().any(|n| *n <= 1e-6) {
                continue;
            }
            // Derive resolution from the covered image rectangle, independent
            // of camera zoom. Bound scratch memory for very large surfaces.
            let [uv_min, uv_max] = bounds(d.mesh.uv.iter().copied());
            let mut resolution = dim;
            if let Some(sheet) = m.sheet {
                let pixels = self.textures[sheet as usize].size();
                for i in 0..2 {
                    resolution[i] = resolution[i].max((uv_max[i] - uv_min[i]) * pixels[i] as f32);
                }
            }
            let size = resolution.map(|v| v.round().clamp(1., 1024.) as u32);
            let step: Point = std::array::from_fn(|i| dim[i] / size[i] as f32);
            let local = |p: Point| std::array::from_fn(|i| lo[i] + step[i] * p[i]);
            let offset = |x: u32, y: u32| (y * size[0] + x) as usize;
            let mut occupied = vec![false; (size[0] * size[1]) as usize];
            for &face in d.mesh.indices.as_chunks::<3>().0 {
                let [a, b] = bounds(face.map(|i| d.mesh.points[i as usize]));
                let range = |i: usize| {
                    let u = ((a[i] - lo[i]) / step[i]).floor() as u32;
                    let v = ((b[i] - lo[i]) / step[i]).ceil() as u32;
                    u..v.min(size[i])
                };
                for y in range(1) {
                    for x in range(0) {
                        let slot = &mut occupied[offset(x, y)];
                        let p = local([x as f32 + 0.5, y as f32 + 0.5]);
                        if *slot
                            || order::triangle(d, face, p, inverse, self.textures, true).is_none()
                        {
                            continue;
                        }
                        let covered = |id: u32| {
                            masks.get(&id).is_some_and(|set| {
                                set.iter().any(|v| {
                                    order::fragment(v, d.transform.map(p), self.textures).is_some()
                                })
                            })
                        };
                        *slot = match d.clip {
                            Clip::Inside(id) => covered(id),
                            Clip::Outside(id) => !covered(id),
                            _ => true,
                        };
                    }
                }
            }
            for shape in collider(size, |[x, y]| occupied[offset(x, y)])? {
                for (a, b) in shape.edges() {
                    edge(local(a), local(b))?;
                }
            }
        }
        Ok(out)
    }
}
