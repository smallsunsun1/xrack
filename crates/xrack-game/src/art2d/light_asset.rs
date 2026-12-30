//! Dense probe pages are external to both the game and world manifest.
//! The content address verifies transport. A separate source identity ties
//! each page to the geometry and material inputs used to bake it.
use super::*;

const MAGIC: &[u8; 4] = b"XRL1";
const HEADER: usize = 4 + 8 + 8 + 16;
const STRIDE: usize = 8 * 4;

impl LightMap {
    pub const MAX_BYTES: usize = HEADER + 1024 * 1024 * STRIDE;
    pub fn validate(&self) -> Result<()> {
        let [w, h] = self.size;
        require(
            (1..=1024).contains(&w) && (1..=1024).contains(&h),
            "Invalid light map size",
        )?;
        let n = (w * h) as usize;
        let [a, b] = self.bounds;
        require(
            valid(a)
                && valid(b)
                && a[0] < b[0]
                && a[1] < b[1]
                && self.direct.len() == n
                && self.indirect.len() == n
                && self.distance.len() == n
                && self.ao.len() == n,
            "Invalid light map dimensions or bounds",
        )?;
        require(
            self.direct
                .iter()
                .chain(&self.indirect)
                .flatten()
                .all(|v| v.is_finite() && *v >= 0.)
                && self.distance.iter().all(|v| v.is_finite())
                && self.ao.iter().all(|v| (0.0..=1.).contains(v)),
            "Invalid light map radiance, occlusion or distance",
        )
    }
    pub fn encode(&self, source: u64) -> Result<Vec<u8>> {
        self.validate()?;
        let mut out = Vec::with_capacity(HEADER + STRIDE * self.ao.len());
        out.extend(MAGIC);
        out.extend(source.to_le_bytes());
        for side in self.size {
            out.extend(side.to_le_bytes());
        }
        for v in self.bounds.into_iter().flatten() {
            out.extend(v.to_le_bytes());
        }
        for i in 0..self.ao.len() {
            for v in self.direct[i]
                .into_iter()
                .chain(self.indirect[i])
                .chain([self.distance[i], self.ao[i]])
            {
                out.extend(v.to_le_bytes());
            }
        }
        Ok(out)
    }
    pub fn decode(data: &[u8], source: u64) -> Result<Self> {
        require(
            (HEADER..=Self::MAX_BYTES).contains(&data.len()) && data.starts_with(MAGIC),
            "Invalid light map file",
        )?;
        require(
            data[4..12] == source.to_le_bytes(),
            "Light map belongs to a different world revision",
        )?;
        let mut header = data[12..HEADER]
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes);
        let mut next = || {
            header
                .next()
                .ok_or_else(|| "Short light map header".to_string())
        };
        let size = [next()?, next()?];
        let mut bounds = [[0.; 2]; 2];
        for v in bounds.iter_mut().flatten() {
            *v = f32::from_bits(next()?);
        }
        require(
            size.iter().all(|&i| (1..=1024).contains(&i)),
            "Invalid light map resolution",
        )?;
        let n = (size[0] * size[1]) as usize;
        require(
            data.len() == HEADER + n * STRIDE,
            "Incorrect light map length",
        )?;
        let mut map = Self {
            size,
            bounds,
            direct: Vec::with_capacity(n),
            indirect: Vec::with_capacity(n),
            distance: Vec::with_capacity(n),
            ao: Vec::with_capacity(n),
        };
        for row in data[HEADER..].as_chunks::<STRIDE>().0 {
            let cells = row.as_chunks::<4>().0;
            let read = |i: usize| f32::from_le_bytes(cells[i]);
            map.direct.push([read(0), read(1), read(2)]);
            map.indirect.push([read(3), read(4), read(5)]);
            map.distance.push(read(6));
            map.ao.push(read(7));
        }
        map.validate()?;
        Ok(map)
    }
}
impl WorldIndex {
    /// Exclude the light asset itself and non-visual level annotations.
    /// The referenced chunks and atlas already use content-addressed names.
    pub fn light_key(&self) -> Result<u64> {
        let input = (
            &self.layout,
            &self.palette,
            &self.layers,
            &self.strips,
            &self.lights,
            &self.atlas,
            &self.chunks,
        );
        let mut bytes = serde_json::to_vec(&input).map_err(|e| e.to_string())?;
        for marker in &self.landmarks {
            serde_json::to_writer(&mut bytes, marker).map_err(|e| e.to_string())?;
        }
        Ok(bytes.into_iter().fold(0xcbf29ce484222325u64, |a, b| {
            (a ^ u64::from(b)).wrapping_mul(0x100000001b3)
        }))
    }
    pub fn load_light_map(
        &self,
        mut fetch: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Option<LightMap>> {
        let Some(name) = self.light_map.as_deref() else {
            return Ok(None);
        };
        self.world()?;
        let bytes = fetch(name)?;
        require(bytes.len() <= LightMap::MAX_BYTES, "Oversized light map")?;
        require(
            crate::asset_id::matches(name, &bytes),
            "Broken light map checksum",
        )?;
        LightMap::decode(&bytes, self.light_key()?).map(Some)
    }
}
