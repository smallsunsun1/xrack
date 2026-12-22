//! Per-scene art planes share tile identity, frame and transform semantics
//! with TileStageLayer. Art never changes terrain height or traversal.
use super::{Grid, invalid};
use crate::{
    map::{EditChoice, EditConflict, reconcile},
    terrain::TileBrush,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io, sync::Arc};
use xrack_ecs::AssetRef;
use xrack_runtime::{
    native::stage,
    world::{TileStageLayer, TileStageLayerPlane},
};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TileLayer {
    pub image: String,
    pub grid: Grid,
    pub visible: bool,
    pub locked: bool,
    /// Percent, independent of the source PNG alpha.
    pub opacity: u8,
    size: [usize; 2],
    #[serde(with = "record")]
    art: Arc<TileStageLayer>,
}
// The generated stage record contains only an identifier, a unit enum
// and integer vectors. Comparisons therefore have total equality.
impl Eq for TileLayer {}
impl std::fmt::Debug for TileLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileLayer")
            .field("name", &self.art.id)
            .field("plane", &self.art.plane)
            .field("image", &self.image)
            .field("grid", &self.grid)
            .field("size", &self.size)
            .field("visible", &self.visible)
            .field("locked", &self.locked)
            .field("opacity", &self.opacity)
            .finish_non_exhaustive()
    }
}
// Keep Serde in the game crate. The runtime record is generated from .xr.
// Scene history shares immutable cell arrays until a brush actually writes.
mod record {
    use super::*;
    #[derive(Serialize, Deserialize)]
    #[serde(remote = "TileStageLayerPlane", rename_all = "snake_case")]
    enum Plane {
        Below,
        Above,
    }
    #[derive(Serialize, Deserialize)]
    #[serde(remote = "TileStageLayer", deny_unknown_fields)]
    struct Layer {
        id: String,
        #[serde(with = "Plane")]
        plane: TileStageLayerPlane,
        frames: Vec<i64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        transforms: Vec<i64>,
    }
    pub fn serialize<S: serde::Serializer>(art: &TileStageLayer, s: S) -> Result<S::Ok, S::Error> {
        Layer::serialize(art, s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Arc<TileStageLayer>, D::Error> {
        Layer::deserialize(d).map(Arc::new)
    }
}

fn count([w, h]: [usize; 2]) -> io::Result<usize> {
    w.checked_mul(h)
        .filter(|n| (1..=131_072).contains(n))
        .ok_or_else(|| invalid("Invalid tile layer dimensions"))
}
impl TileLayer {
    pub fn new(id: String, image: String, grid: Grid, size: [usize; 2]) -> io::Result<Self> {
        let art = TileStageLayer {
            id,
            plane: TileStageLayerPlane::Below,
            frames: vec![-1; count(size)?],
            transforms: vec![],
        };
        Self::from_stage(art, image, grid, size)
    }
    pub fn from_stage(
        art: TileStageLayer,
        image: String,
        grid: Grid,
        size: [usize; 2],
    ) -> io::Result<Self> {
        let result = Self {
            art: Arc::new(art),
            image,
            grid,
            size,
            visible: true,
            locked: false,
            opacity: 100,
        };
        result.validate(size)?;
        Ok(result)
    }
    pub fn stage(&self) -> &TileStageLayer {
        &self.art
    }
    pub fn id(&self) -> &str {
        &self.art.id
    }
    pub fn size(&self) -> [usize; 2] {
        self.size
    }
    pub fn above(&self) -> bool {
        self.art.plane == TileStageLayerPlane::Above
    }
    pub fn set_above(&mut self, above: bool) {
        if self.above() != above {
            Arc::make_mut(&mut self.art).plane = if above {
                TileStageLayerPlane::Above
            } else {
                TileStageLayerPlane::Below
            };
        }
    }
    pub fn rename(&mut self, id: String) -> io::Result<()> {
        if !stage::valid_id(&id) {
            return Err(invalid("Invalid tile layer name"));
        }
        if id != self.art.id {
            Arc::make_mut(&mut self.art).id = id;
        }
        Ok(())
    }
    pub fn validate(&self, size: [usize; 2]) -> io::Result<()> {
        let limit = i64::from(self.grid.count()?);
        let n = count(size)?;
        let art = &self.art;
        if self.size != size
            || self.opacity > 100
            || !stage::valid_id(&art.id)
            || AssetRef::new(&self.image)
                .ok()
                .is_none_or(|k| k.key().is_none())
            || art.frames.len() != n
            || !(art.transforms.is_empty() || art.transforms.len() == n)
        {
            return Err(invalid("Invalid tile layer settings"));
        }
        if (0..n).any(|i| {
            let (frame, bits) = self.cell(i);
            frame >= limit || !stage::valid_cell(frame, bits)
        }) {
            return Err(invalid("Invalid tile layer frame or transform"));
        }
        Ok(())
    }
    pub fn at(&self, [x, y]: [usize; 2]) -> Option<(i64, i64)> {
        if x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        let i = y.checked_mul(self.size[0])?.checked_add(x)?;
        self.art.frames.get(i).map(|_| self.cell(i))
    }
    fn cell(&self, i: usize) -> (i64, i64) {
        (
            self.art.frames[i],
            self.art.transforms.get(i).copied().unwrap_or(0),
        )
    }
    fn put(art: &mut TileStageLayer, i: usize, (frame, bits): (i64, i64)) {
        art.frames[i] = frame;
        if bits != 0 && art.transforms.is_empty() {
            art.transforms.resize(art.frames.len(), 0);
        }
        if !art.transforms.is_empty() {
            art.transforms[i] = bits;
        }
    }
    /// Negative one erases a tile. Flood considers the frame and transform
    /// together, so the edge of a rotated motif is a fill boundary.
    pub fn paint(
        &mut self,
        path: &[[usize; 2]],
        brush: TileBrush,
        frame: i64,
        bits: i64,
    ) -> io::Result<usize> {
        if self.locked || !self.visible {
            return Err(invalid("Unlock and show the tile layer before painting"));
        }
        if self.art.frames.len() != count(self.size)?
            || !(self.art.transforms.is_empty()
                || self.art.transforms.len() == self.art.frames.len())
            || frame >= i64::from(self.grid.count()?)
            || !(0..=7).contains(&bits)
        {
            return Err(invalid("Invalid tile layer brush"));
        }
        let value = (frame, if frame < 0 { 0 } else { bits });
        if !stage::valid_cell(value.0, value.1) {
            return Err(invalid("Invalid tile layer brush"));
        }
        let mut edits = brush.indices(self.size, path, |i, j| self.cell(i) == self.cell(j))?;
        edits.retain(|&i| self.cell(i) != value);
        if edits.is_empty() {
            return Ok(0);
        }
        let art = Arc::make_mut(&mut self.art);
        for &i in &edits {
            Self::put(art, i, value);
        }
        if value.1 == 0 && art.transforms.iter().all(|&v| v == 0) {
            art.transforms.clear();
        }
        Ok(edits.len())
    }
}

pub fn validate_layers(layers: &[TileLayer], size: [usize; 2]) -> io::Result<()> {
    if layers.len() > stage::MAX_LAYERS {
        return Err(invalid("Too many tile layers"));
    }
    let mut names = BTreeSet::new();
    for layer in layers {
        if !names.insert(layer.id()) {
            return Err(invalid("Tile layer names must be unique"));
        }
        layer.validate(size)?;
    }
    Ok(())
}

/// A transform and frame are a single edit. Two authors can paint disjoint
/// cells or change a layer's opacity and artwork independently. Replacing
/// the frame grid or concurrently changing the stack needs an explicit choice.
pub(crate) fn merge_layers(
    [base, local, remote]: [Vec<TileLayer>; 3],
    choose: &mut impl FnMut(EditConflict) -> io::Result<EditChoice>,
) -> io::Result<Vec<TileLayer>> {
    if local == base {
        return Ok(remote);
    }
    if remote == base || local == remote {
        return Ok(local);
    }
    let order = |layers: &[TileLayer]| {
        layers
            .iter()
            .map(|v| v.id().to_string())
            .collect::<Vec<_>>()
    };
    let base_ids = order(&base);
    let left = order(&local);
    let right = order(&remote);
    let ids = |v: &Vec<String>| v.iter().cloned().collect::<BTreeSet<_>>();
    if ids(&base_ids) != ids(&left) || ids(&base_ids) != ids(&right) {
        return reconcile("Tile layer stack", &base, &local, &remote, choose);
    }
    let order = reconcile("Tile layer order", &base_ids, &left, &right, choose)?;
    let mut out = Vec::new();
    for name in order {
        let [a, b, c] =
            [&base, &local, &remote].map(|layers| layers.iter().find(|layer| layer.id() == name));
        let (Some(a), Some(b), Some(c)) = (a, b, c) else {
            return Err(invalid("Missing tile layer in merge"));
        };
        let label = format!("Tile layer {name}");
        if [b, c]
            .iter()
            .any(|v| v.size != a.size || v.grid != a.grid || v.image != a.image)
        {
            out.push(reconcile(&label, a, b, c, choose)?);
            continue;
        }
        let mut layer = a.clone();
        macro_rules! merge {
            ($field:ident) => {
                layer.$field = reconcile(
                    &format!("{label} · {}", stringify!($field)),
                    &a.$field,
                    &b.$field,
                    &c.$field,
                    choose,
                )?;
            };
        }
        merge!(visible);
        merge!(locked);
        merge!(opacity);
        layer.set_above(reconcile(
            &format!("{label} · plane"),
            &a.above(),
            &b.above(),
            &c.above(),
            choose,
        )?);
        for i in 0..a.art.frames.len() {
            let (old, l, r) = (a.cell(i), b.cell(i), c.cell(i));
            let value = if l == old {
                r
            } else if r == old || l == r {
                l
            } else {
                reconcile(
                    &format!("{label} · cell {},{}", i % a.size[0], i / a.size[0]),
                    &old,
                    &l,
                    &r,
                    choose,
                )?
            };
            if value != old {
                TileLayer::put(Arc::make_mut(&mut layer.art), i, value);
            }
        }
        out.push(layer);
    }
    Ok(out)
}
