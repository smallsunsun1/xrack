//! Embedded Aseprite tileset rasters. Tile IDs are independent of the
//! display-only base index. Apply flips in destination coordinates.
use super::*;
pub(super) struct Set {
    pub id: u32,
    count: u32,
    size: [u32; 2],
    pixels: Vec<u8>,
}
impl Set {
    pub fn read(c: &mut Reader<'_>, width: usize, budget: &mut Budget) -> Result<Self> {
        let id = c.dword()?;
        let flags = c.dword()?;
        let count = c.dword()?;
        let size = [u32::from(c.short()?), u32::from(c.short()?)];
        let per = pixels(size)?;
        c.take(16)?;
        c.string()?;
        if flags & 1 != 0 {
            c.take(8)?;
        }
        check(
            flags & 2 != 0,
            "Embed external Aseprite tiles before importing",
        )?;
        check(
            flags & 4 != 0,
            "Aseprite tilesets must use empty tile ID zero",
        )?;
        let n = per
            .checked_mul(count as usize)
            .and_then(|n| n.checked_mul(width))
            .filter(|&v| v > 0 && v <= MAX_DECODED)
            .ok_or_else(|| bad("Invalid tileset dimensions"))?;
        budget.reserve(n)?;
        let len = c.dword()? as usize;
        let pixels = inflate(c.take(len)?, n)?;
        Ok(Self {
            id,
            count,
            size,
            pixels,
        })
    }
    pub fn render(
        &self,
        c: &mut Reader<'_>,
        width: usize,
        transparent: u8,
        budget: &mut Budget,
    ) -> Result<([u32; 2], Vec<u8>)> {
        let dims = [u32::from(c.short()?), u32::from(c.short()?)];
        let cells = pixels(dims)?;
        let stride = match c.short()? {
            8 => 1,
            16 => 2,
            32 => 4,
            _ => return Err(bad("Unsupported Aseprite tile word width")),
        };
        let [tile_id, h, v, d] = [c.dword()?, c.dword()?, c.dword()?, c.dword()?];
        let flags = h | v | d;
        check(
            tile_id != 0
                && tile_id & flags == 0
                && h.count_ones() == 1
                && v.count_ones() == 1
                && d.count_ones() == 1
                && flags.count_ones() == 3,
            "Overlapping or invalid tile masks",
        )?;
        c.take(10)?;
        let [w, height] = self.size.map(|x| x as usize);
        let size = [dims[0] * self.size[0], dims[1] * self.size[1]];
        let n = pixels(size)?;
        budget.reserve(4 * n)?;
        let words = inflate(c.data, cells * stride)?;
        let mut image = vec![if width == 1 { transparent } else { 0 }; n * width];
        for (index, bytes) in words.chunks_exact(stride).enumerate() {
            let mut word = [0; 4];
            word[..stride].copy_from_slice(bytes);
            let word = u32::from_le_bytes(word);
            let id = (word & tile_id) >> tile_id.trailing_zeros();
            if id == 0 {
                continue;
            }
            check(id < self.count, "Tile refers to a missing image")?;
            let start = id as usize * w * height;
            let ox = index % dims[0] as usize * w;
            let oy = index / dims[0] as usize * height;
            check(
                word & d == 0 || w == height,
                "Diagonal flips require square Aseprite tiles",
            )?;
            for y in 0..height {
                for x in 0..w {
                    let mut u = if word & h != 0 { w - x - 1 } else { x };
                    let mut t = if word & v != 0 { height - y - 1 } else { y };
                    if word & d != 0 {
                        std::mem::swap(&mut u, &mut t);
                    }
                    let src = (start + t * w + u) * width;
                    let dst = ((oy + y) * size[0] as usize + ox + x) * width;
                    image[dst..dst + width].copy_from_slice(&self.pixels[src..src + width]);
                }
            }
        }
        Ok((size, image))
    }
}
