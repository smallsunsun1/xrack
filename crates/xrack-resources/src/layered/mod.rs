//! Layered art import for build tools. Decoded cels are straight-alpha RGBA8
//! on a common canvas. Linked Aseprite cels share their pixel payloads.
use std::{io, sync::Arc};
mod ase;
mod photoshop;
#[cfg(test)]
mod tests;
mod tiles;

pub type Result<T> = io::Result<T>;
fn bad(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.into())
}
fn check(ok: bool, reason: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(bad(reason)) }
}
const MAX_LAYERS: usize = 4096;
const MAX_FRAMES: usize = 4096;
const MAX_CELS: usize = 1 << 17;
const MAX_DECODED: usize = 256 * 1024 * 1024;
fn pixels([w, h]: [u32; 2]) -> Result<usize> {
    let n = u64::from(w) * u64::from(h);
    check(
        w.max(h) <= 16384 && n > 0 && n <= 16_777_216,
        "Invalid artwork dimensions",
    )?;
    Ok(n as usize)
}
#[derive(Default)]
struct Budget(usize);
impl Budget {
    fn reserve(&mut self, n: usize) -> Result<()> {
        self.0 = self
            .0
            .checked_add(n)
            .filter(|v| *v <= MAX_DECODED)
            .ok_or_else(|| bad("Layered image exceeds 256 MiB decoded budget"))?;
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Reader<'a> {
    data: &'a [u8],
    little: bool,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .data
            .split_at_checked(n)
            .ok_or_else(|| bad("Truncated artwork data"))?;
        self.data = tail;
        Ok(head)
    }
    fn sub(&mut self, n: usize) -> Result<Self> {
        Ok(Self {
            data: self.take(n)?,
            little: self.little,
        })
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn short(&mut self) -> Result<u16> {
        let bytes = self.take(2)?.try_into().map_err(|_| bad("Missing word"))?;
        Ok(if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }
    fn dword(&mut self) -> Result<u32> {
        let bytes = self
            .take(4)?
            .try_into()
            .map_err(|_| bad("Missing length"))?;
        Ok(if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }
    fn length(&mut self, wide: bool) -> Result<usize> {
        if wide {
            usize::try_from(u64::from_be_bytes(
                self.take(8)?
                    .try_into()
                    .map_err(|_| bad("Missing PSB length"))?,
            ))
            .map_err(|_| bad("PSB length out of range"))
        } else {
            Ok(self.dword()? as usize)
        }
    }
    fn string(&mut self) -> Result<String> {
        let n = self.short()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| bad("Invalid UTF-8 layer name"))
    }
}
pub fn inflate(bytes: &[u8], expected: usize) -> Result<Vec<u8>> {
    check(
        expected > 0 && expected <= MAX_DECODED,
        "Invalid decompressed payload size",
    )?;
    let mut decoded = vec![0; expected + 1];
    let mut decoder = flate2::Decompress::new(true);
    let state = decoder
        .decompress(bytes, &mut decoded, flate2::FlushDecompress::Finish)
        .map_err(|_| bad("Invalid zlib stream"))?;
    check(
        state == flate2::Status::StreamEnd && decoder.total_out() == expected as u64,
        "Mismatched compressed payload length",
    )?;
    decoded.truncate(expected);
    Ok(decoded)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
    Subtract,
    Difference,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Stable persistent key. Prefer native IDs and use hierarchical names
    /// with a sibling ordinal for sources that omit them.
    pub key: String,
    pub name: String,
    pub parent: Option<usize>,
    pub visible: bool,
    pub opacity: u8,
    pub blend: Mode,
    pub group: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Cel {
    pub layer: usize,
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub opacity: u8,
    pub order: i32,
    pub rgba: Arc<[u8]>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub millis: u32,
    pub cels: Vec<Cel>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
    PingPong,
    PingPongReverse,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub name: String,
    pub from: u16,
    pub to: u16,
    pub direction: Direction,
    pub repeat: u16,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub name: String,
    pub frame: u32,
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub pivot: Option<[i32; 2]>,
    pub center: Option<[i32; 4]>,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Artwork {
    pub size: [u32; 2],
    pub layers: Vec<Layer>,
    pub frames: Vec<Frame>,
    pub tags: Vec<Tag>,
    pub slices: Vec<Slice>,
    pub warnings: Vec<String>,
}
impl Artwork {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        check(bytes.len() <= MAX_DECODED, "Layered input exceeds 256 MiB")?;
        let mut out = if bytes.starts_with(b"8BPS") {
            photoshop::decode(Reader {
                data: bytes,
                little: false,
            })?
        } else if bytes.get(4..6) == Some(&[0xe0, 0xa5]) {
            ase::decode(Reader {
                data: bytes,
                little: true,
            })?
        } else {
            return Err(bad("Expected a PSD, PSB or Aseprite file"));
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut serial = std::collections::BTreeMap::new();
        let mut nodes = 0;
        let mut order = Vec::new();
        for i in 0..out.layers.len() {
            let layer = &out.layers[i];
            let mut parent = layer.parent;
            let mut depth = 0;
            while let Some(index) = parent {
                depth += 1;
                check(
                    depth <= 64 && index < out.layers.len() && out.layers[index].group,
                    "Invalid nested layer group",
                )?;
                parent = out.layers[index].parent;
            }
            order.push((depth, i));
        }
        order.sort_unstable();
        for (_, i) in order {
            let layer = &out.layers[i];
            let key = if layer.key.is_empty() {
                let path = layer.parent.map_or("", |p| out.layers[p].key.as_str());
                let label = format!(
                    "{path}/{}",
                    layer
                        .name
                        .replace('%', "%25")
                        .replace('/', "%2F")
                        .replace('#', "%23")
                );
                let n = serial.entry(label.clone()).or_insert(0usize);
                *n += 1;
                format!("{label}#{n}")
            } else {
                layer.key.clone()
            };
            check(
                key.len() <= 4096 && seen.insert(key.clone()),
                "Invalid or duplicate layer identity",
            )?;
            out.layers[i].key = key;
        }
        for f in &mut out.frames {
            nodes += f.cels.len();
            check(nodes <= MAX_CELS, "Too many animation cels")?;
            // At equal effective order Aseprite sorts by signed relative Z.
            f.cels
                .sort_by_key(|c| (c.order, std::cmp::Reverse(c.layer)));
            for c in &f.cels {
                check(
                    c.layer < out.layers.len() && c.rgba.len() == pixels(c.size)? * 4,
                    "Malformed raster layer",
                )?;
            }
        }
        Ok(out)
    }
    pub fn composite(&self, frame: usize) -> Result<Vec<u8>> {
        let source = self.frames.get(frame).ok_or_else(|| bad("Missing frame"))?;
        let mut out = vec![0; pixels(self.size)? * 4];
        let [width, height] = self.size;
        for c in &source.cels {
            let layer = self
                .layers
                .get(c.layer)
                .ok_or_else(|| bad("Missing layer"))?;
            let mut a = c.opacity as f32 / 255.;
            let mut id = Some(c.layer);
            for _ in 0..=64 {
                let Some(i) = id else { break };
                let style = self
                    .layers
                    .get(i)
                    .ok_or_else(|| bad("Invalid parent layer"))?;
                if !style.visible {
                    a = 0.;
                    break;
                }
                a *= style.opacity as f32 / 255.;
                id = style.parent;
            }
            if a == 0. {
                continue;
            }
            check(
                id.is_none() && pixels(c.size)? * 4 == c.rgba.len(),
                "Invalid cel",
            )?;
            let [w, h] = c.size;
            for y in 0..h {
                let row = i64::from(c.at[1]) + i64::from(y);
                if row < 0 || row >= i64::from(height) {
                    continue;
                }
                for x in 0..w {
                    let col = i64::from(c.at[0]) + i64::from(x);
                    if col < 0 || col >= i64::from(width) {
                        continue;
                    }
                    let dst = &mut out.as_chunks_mut::<4>().0
                        [row as usize * width as usize + col as usize];
                    let src = c.rgba.as_chunks::<4>().0[(y * w + x) as usize];
                    blend(dst, src, a, layer.blend);
                }
            }
        }
        Ok(out)
    }
}
fn blend(back: &mut [u8; 4], src: [u8; 4], mult: f32, mode: Mode) {
    let a = mult * src[3] as f32 / 255.;
    let b = back[3] as f32 / 255.;
    let alpha = a + b - a * b;
    if alpha <= 0. {
        return;
    }
    for k in 0..3 {
        let x = src[k] as f32 / 255.;
        let y = back[k] as f32 / 255.;
        let mix = match mode {
            Mode::Normal => x,
            Mode::Multiply => x * y,
            Mode::Screen => x + y - x * y,
            Mode::Overlay => {
                if y < 0.5 {
                    2. * x * y
                } else {
                    1. - 2. * (1. - x) * (1. - y)
                }
            }
            Mode::Darken => x.min(y),
            Mode::Lighten => x.max(y),
            Mode::Add => (x + y).min(1.),
            Mode::Subtract => (y - x).max(0.),
            Mode::Difference => (x - y).abs(),
        };
        back[k] =
            (((a * (1. - b) * x + b * (1. - a) * y + a * b * mix) / alpha) * 255.).round() as u8;
    }
    back[3] = (alpha * 255.).round() as u8;
}
