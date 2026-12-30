//! Aseprite sprite files. See https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md
use super::*;
use std::collections::BTreeMap;

fn mode(code: u16) -> Result<Mode> {
    Ok(match code {
        0 => Mode::Normal,
        1 => Mode::Multiply,
        2 => Mode::Screen,
        3 => Mode::Overlay,
        4 => Mode::Darken,
        5 => Mode::Lighten,
        10 => Mode::Difference,
        16 => Mode::Add,
        17 => Mode::Subtract,
        _ => return Err(bad(format!("Unsupported Aseprite blend {code}"))),
    })
}

struct Palette {
    entries: [[u8; 4]; 256],
    modern: bool,
}
impl Palette {
    fn update(&mut self, c: &mut Reader<'_>, kind: u16) -> Result<()> {
        if kind == 0x2019 {
            self.modern = true;
            let n = c.dword()?;
            let a = c.dword()?;
            let b = c.dword()?;
            check(a <= b && b < n && n <= 256, "Invalid indexed palette range")?;
            c.take(8)?;
            for i in a..=b {
                let flags = c.short()?;
                self.entries[i as usize].copy_from_slice(c.take(4)?);
                if flags & 1 != 0 {
                    c.string()?;
                }
            }
        } else if !self.modern {
            let mut i = 0;
            for _ in 0..c.short()? {
                i += c.byte()? as usize;
                let n = match c.byte()? {
                    0 => 256,
                    x => x as usize,
                };
                check(i + n <= 256, "Invalid palette packet")?;
                for _ in 0..n {
                    for k in 0..3 {
                        let x = c.byte()?;
                        self.entries[i][k] = if kind == 0x0011 {
                            ((u16::from(x.min(63)) * 255 + 31) / 63) as u8
                        } else {
                            x
                        };
                    }
                    self.entries[i][3] = 255;
                    i += 1;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Raw {
    size: [u32; 2],
    data: Arc<[u8]>,
}
struct File {
    result: Artwork,
    width: usize,
    flags: u32,
    transparent: u8,
    background: Vec<bool>,
    tiles: Vec<Option<u32>>,
    sheets: BTreeMap<u32, tiles::Set>,
    parents: Vec<usize>,
    palette: Palette,
    originals: BTreeMap<(usize, usize), Raw>,
    budget: Budget,
}
impl File {
    fn layer(&mut self, c: &mut Reader<'_>) -> Result<()> {
        let flags = c.short()?;
        let kind = c.short()?;
        let depth = c.short()? as usize;
        check(
            depth <= self.parents.len() && depth <= 64 && self.result.layers.len() < MAX_LAYERS,
            "Invalid Aseprite layer nesting",
        )?;
        check(kind <= 2, "Unknown Aseprite layer type")?;
        c.take(4)?;
        let blend = mode(c.short()?)?;
        let opacity = c.byte()?;
        c.take(3)?;
        let name = c.string()?;
        self.tiles
            .push(if kind == 2 { Some(c.dword()?) } else { None });
        let key = if self.flags & 4 != 0 {
            let id = c.take(16)?;
            format!(
                "ase-{}",
                id.iter().map(|b| format!("{b:02x}")).collect::<String>()
            )
        } else {
            String::new()
        };
        self.parents.truncate(depth);
        let group = kind == 1;
        let parent = self.parents.last().copied();
        if group {
            self.parents.push(self.result.layers.len());
        }
        let opacity = if self.flags & 1 == 0 || group && self.flags & 2 == 0 {
            255
        } else {
            opacity
        };
        if group && (opacity != 255 || blend != Mode::Normal) {
            self.result.warnings.push(format!("Group '{name}' is imported as individual layers. Flattened group blending is approximate."));
        }
        self.result.layers.push(Layer {
            key,
            name,
            parent,
            visible: flags & 1 != 0,
            group,
            blend,
            opacity,
        });
        self.background.push(kind == 0 && flags & 8 != 0);
        Ok(())
    }
    fn cel(&mut self, c: &mut Reader<'_>, frame: usize) -> Result<Cel> {
        let layer = c.short()? as usize;
        check(
            self.result.layers.get(layer).is_some_and(|l| !l.group)
                && self.originals.len() < MAX_CELS
                && !self.originals.contains_key(&(frame, layer)),
            "Invalid cel layer or duplicate cel",
        )?;
        let at = [c.short()? as i16 as i32, c.short()? as i16 as i32];
        let opacity = c.byte()?;
        let kind = c.short()?;
        let z = c.short()? as i16 as i32;
        c.take(5)?;
        let raw = match kind {
            0 | 2 => {
                let size = [u32::from(c.short()?), u32::from(c.short()?)];
                let n = pixels(size)?;
                self.budget.reserve(4 * n)?;
                let bytes = n * self.width;
                let data = if kind == 2 {
                    inflate(c.data, bytes)?
                } else {
                    c.take(bytes)?.to_vec()
                };
                Raw {
                    size,
                    data: data.into(),
                }
            }
            1 => {
                let link = c.short()? as usize;
                check(link < frame, "A linked cel must point to an earlier frame")?;
                self.originals
                    .get(&(link, layer))
                    .ok_or_else(|| bad("Missing linked cel"))?
                    .clone()
            }
            3 => {
                let id =
                    self.tiles[layer].ok_or_else(|| bad("Tilemap cel requires a tile layer"))?;
                let set = self
                    .sheets
                    .get(&id)
                    .ok_or_else(|| bad("Missing embedded Aseprite tileset"))?;
                let (size, bytes) =
                    set.render(c, self.width, self.transparent, &mut self.budget)?;
                Raw {
                    size,
                    data: bytes.into(),
                }
            }
            _ => return Err(bad("Unsupported Aseprite cel encoding")),
        };
        self.originals.insert((frame, layer), raw.clone());
        Ok(Cel {
            size: raw.size,
            at,
            layer,
            order: layer as i32 + z,
            rgba: raw.data,
            opacity,
        })
    }
    fn tags(&mut self, c: &mut Reader<'_>, frames: usize) -> Result<()> {
        let count = c.short()?;
        check(
            self.result.tags.len() + count as usize <= 4096,
            "Too many animation tags",
        )?;
        c.take(8)?;
        for _ in 0..count {
            let from = c.short()?;
            let to = c.short()?;
            let direction = match c.byte()? {
                0 => Direction::Forward,
                1 => Direction::Reverse,
                2 => Direction::PingPong,
                3 => Direction::PingPongReverse,
                _ => return Err(bad("Unknown animation direction")),
            };
            let repeat = c.short()?;
            c.take(10)?;
            let name = c.string()?;
            check(
                from <= to && (to as usize) < frames && !name.is_empty(),
                "Invalid tag span",
            )?;
            self.result.tags.push(Tag {
                name,
                from,
                to,
                direction,
                repeat,
            });
        }
        Ok(())
    }
    fn slices(&mut self, c: &mut Reader<'_>, frames: usize) -> Result<()> {
        let count = c.dword()?;
        let flags = c.dword()?;
        c.take(4)?;
        let name = c.string()?;
        check(
            name.len() <= 256
                && count <= 4096
                && self.result.slices.len() + count as usize <= 16384,
            "Too many slice keys",
        )?;
        for _ in 0..count {
            let frame = c.dword()?;
            let at = [c.dword()? as i32, c.dword()? as i32];
            let size = [c.dword()?, c.dword()?];
            check(
                (frame as usize) < frames && size.iter().all(|&n| n <= 16384),
                "Invalid slice key",
            )?;
            let center = if flags & 1 != 0 {
                Some([
                    c.dword()? as i32,
                    c.dword()? as i32,
                    c.dword()? as i32,
                    c.dword()? as i32,
                ])
            } else {
                None
            };
            let pivot = if flags & 2 != 0 {
                Some([c.dword()? as i32, c.dword()? as i32])
            } else {
                None
            };
            self.result.slices.push(Slice {
                name: name.clone(),
                frame,
                at,
                size,
                pivot,
                center,
            });
        }
        Ok(())
    }
    fn frame(&mut self, input: &mut Reader<'_>, index: usize, total: usize) -> Result<()> {
        let len = input.dword()? as usize;
        let mut r = input.sub(
            len.checked_sub(4)
                .ok_or_else(|| bad("Invalid frame size"))?,
        )?;
        check(r.short()? == 0xf1fa, "Invalid Aseprite frame header")?;
        let old = r.short()?;
        let millis = u32::from(r.short()?);
        r.take(2)?;
        let count = r.dword()?;
        let count = if count == 0 { u32::from(old) } else { count };
        check((count as usize) <= r.data.len() / 6, "Invalid chunk count")?;
        // A tileset may follow a referring layer or cel in this frame.
        let mut scan = r;
        for _ in 0..count {
            let size = scan.dword()? as usize;
            let kind = scan.short()?;
            let mut chunk = scan.sub(
                size.checked_sub(6)
                    .ok_or_else(|| bad("Invalid chunk length"))?,
            )?;
            if kind == 0x2023 {
                let set = tiles::Set::read(&mut chunk, self.width, &mut self.budget)?;
                check(
                    self.sheets.len() < MAX_LAYERS && self.sheets.insert(set.id, set).is_none(),
                    "Duplicate or excessive tilesets",
                )?;
            }
        }
        let mut frame = Frame {
            millis: millis.max(1),
            cels: vec![],
        };
        for _ in 0..count {
            let size = r.dword()? as usize;
            let kind = r.short()?;
            let mut c = r.sub(
                size.checked_sub(6)
                    .ok_or_else(|| bad("Invalid chunk size"))?,
            )?;
            match kind {
                0x0004 | 0x0011 | 0x2019 if self.width == 1 => self.palette.update(&mut c, kind)?,
                0x2004 => self.layer(&mut c)?,
                0x2005 => frame.cels.push(self.cel(&mut c, index)?),
                0x2018 => self.tags(&mut c, total)?,
                0x2022 => self.slices(&mut c, total)?,
                _ => {}
            }
        }
        for cel in &mut frame.cels {
            if self.width == 4 {
                continue;
            }
            let n = pixels(cel.size)? * 4;
            self.budget.reserve(n)?;
            let mut rgba = Vec::with_capacity(n);
            for p in cel.rgba.chunks_exact(self.width) {
                let pixel = if self.width == 2 {
                    [p[0], p[0], p[0], p[1]]
                } else if p[0] == self.transparent && !self.background[cel.layer] {
                    [0; 4]
                } else {
                    self.palette.entries[p[0] as usize]
                };
                rgba.extend(pixel);
            }
            cel.rgba = rgba.into();
        }
        self.result.frames.push(frame);
        Ok(())
    }
}
pub(super) fn decode(mut r: Reader<'_>) -> Result<Artwork> {
    let n = r.data.len();
    let mut header = r.sub(128)?;
    check(
        header.dword()? as usize == n && header.short()? == 0xa5e0,
        "Invalid Aseprite size or signature",
    )?;
    let frames = header.short()? as usize;
    check((1..=MAX_FRAMES).contains(&frames), "Invalid frame count")?;
    let size = [u32::from(header.short()?), u32::from(header.short()?)];
    pixels(size)?;
    let width = match header.short()? {
        8 => 1,
        16 => 2,
        32 => 4,
        _ => return Err(bad("Unsupported Aseprite colour depth")),
    };
    let flags = header.dword()?;
    header.take(10)?;
    let transparent = header.byte()?;
    let mut a = File {
        result: Artwork {
            size,
            ..Default::default()
        },
        width,
        flags,
        transparent,
        background: vec![],
        tiles: vec![],
        sheets: BTreeMap::new(),
        parents: vec![],
        palette: Palette {
            entries: [[0, 0, 0, 255]; 256],
            modern: false,
        },
        originals: BTreeMap::new(),
        budget: Budget::default(),
    };
    for i in 0..frames {
        a.frame(&mut r, i, frames)?;
    }
    check(
        r.data.is_empty() && !a.result.layers.is_empty(),
        "Unexpected trailing data or no layers",
    )?;
    Ok(a.result)
}
