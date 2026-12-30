//! Raster PSD/PSB layer records. The additional block lengths differ between
//! PSB and PSD for only a subset of keys. See Adobe Photoshop File Formats.
use super::*;

#[derive(Clone, Copy)]
struct Format {
    wide: bool,
    bytes: usize,
    colors: usize,
}
#[derive(Clone, Copy)]
struct Rectangle {
    at: [i32; 2],
    size: [u32; 2],
}
impl Rectangle {
    fn read(r: &mut Reader<'_>) -> Result<Self> {
        let top = r.dword()? as i32;
        let left = r.dword()? as i32;
        let bottom = r.dword()? as i32;
        let right = r.dword()? as i32;
        check(
            right >= left && bottom >= top,
            "Reversed Photoshop layer bounds",
        )?;
        let size = [right.abs_diff(left), bottom.abs_diff(top)];
        if !size.contains(&0) {
            pixels(size)?;
        }
        Ok(Self {
            at: [left, top],
            size,
        })
    }
}
struct Mask {
    rect: Rectangle,
    default: u8,
    flags: u8,
}
struct Record {
    rect: Rectangle,
    channels: Vec<(i16, usize)>,
    layer: Layer,
    separator: u32,
    mask: Option<Mask>,
}

fn packbits(r: &mut Reader<'_>, count: usize) -> Result<Vec<u8>> {
    let mut row = Vec::with_capacity(count);
    while row.len() < count {
        let code = r.byte()? as i8;
        if code >= 0 {
            let length = code as usize + 1;
            check(
                length <= count - row.len(),
                "PackBits literal exceeds scan line",
            )?;
            row.extend(r.take(length)?);
        } else if code != i8::MIN {
            let length = 1 + code.unsigned_abs() as usize;
            check(
                length <= count - row.len(),
                "PackBits run exceeds scan line",
            )?;
            row.resize(row.len() + length, r.byte()?);
        }
    }
    Ok(row)
}
fn channel(r: &mut Reader<'_>, size: [u32; 2], f: Format, planes: usize) -> Result<Vec<u8>> {
    let n = pixels(size)?;
    let wanted = n
        .checked_mul(planes * f.bytes)
        .filter(|&n| n <= MAX_DECODED)
        .ok_or_else(|| bad("Oversized channel data"))?;
    let stride = size[0] as usize * f.bytes;
    let code = r.short()?;
    let mut data = match code {
        0 => r.take(wanted)?.to_vec(),
        1 => {
            let rows = size[1] as usize * planes;
            let mut lengths = Vec::with_capacity(rows);
            for _ in 0..rows {
                lengths.push(if f.wide {
                    r.dword()? as usize
                } else {
                    r.short()? as usize
                });
            }
            let mut out = Vec::with_capacity(wanted);
            for length in lengths {
                out.extend(packbits(&mut r.sub(length)?, stride)?);
            }
            out
        }
        2 | 3 => inflate(r.data, wanted)?,
        _ => return Err(bad("Unknown Photoshop channel compression")),
    };
    if code == 3 {
        for row in data.chunks_exact_mut(stride) {
            if f.bytes == 1 {
                let mut last = 0u8;
                for v in row {
                    last = last.wrapping_add(*v);
                    *v = last;
                }
            } else {
                let mut last = 0u16;
                for cell in row.as_chunks_mut::<2>().0 {
                    last = last.wrapping_add(u16::from_be_bytes(*cell));
                    *cell = last.to_be_bytes();
                }
            }
        }
    }
    if f.bytes == 2 {
        Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| ((u32::from(u16::from_be_bytes(*v)) + 128) / 257) as u8)
            .collect())
    } else {
        Ok(data)
    }
}
fn block<'a>(r: &mut Reader<'a>, wide: bool, align: usize) -> Result<([u8; 4], Reader<'a>)> {
    let sign = r.take(4)?;
    check(
        sign == b"8BIM" || sign == b"8B64",
        "Invalid Photoshop layer block signature",
    )?;
    let k: [u8; 4] = r
        .take(4)?
        .try_into()
        .map_err(|_| bad("Missing tagged block key"))?;
    let long = wide
        && matches!(
            &k,
            b"LMsk"
                | b"Lr16"
                | b"Lr32"
                | b"Layr"
                | b"Mt16"
                | b"Mt32"
                | b"Mtrn"
                | b"Alph"
                | b"FMsk"
                | b"lnk2"
                | b"FEid"
                | b"FXid"
                | b"PxSD"
        );
    let length = r.length(long)?;
    let data = r.sub(length)?;
    let padding = (align - length % align) % align;
    if !r.data.is_empty() {
        r.take(padding)?;
    }
    Ok((k, data))
}
fn record(r: &mut Reader<'_>, f: Format, notes: &mut Vec<String>) -> Result<Record> {
    let rect = Rectangle::read(r)?;
    let count = r.short()? as usize;
    check(count <= 56, "Invalid layer channel count")?;
    let mut channels = Vec::new();
    for _ in 0..count {
        let id = r.short()? as i16;
        check(
            !channels.iter().any(|&(old, _)| old == id),
            "Duplicate Photoshop channel",
        )?;
        channels.push((id, r.length(f.wide)?));
    }
    check(r.take(4)? == b"8BIM", "Invalid Photoshop blend signature")?;
    let blend = match r.take(4)? {
        b"norm" | b"pass" => Mode::Normal,
        b"mul " => Mode::Multiply,
        b"scrn" => Mode::Screen,
        b"over" => Mode::Overlay,
        b"dark" => Mode::Darken,
        b"lite" => Mode::Lighten,
        b"lddg" => Mode::Add,
        b"fsub" => Mode::Subtract,
        b"diff" => Mode::Difference,
        _ => {
            return Err(bad(
                "Unsupported Photoshop layer blend. Rasterize this layer before import.",
            ));
        }
    };
    let opacity = r.byte()?;
    let clipped = r.byte()? != 0;
    let flags = r.byte()?;
    r.take(1)?;
    let extra = r.dword()? as usize;
    let mut more = r.sub(extra)?;
    let mask_size = more.dword()? as usize;
    let mask = if mask_size == 0 {
        None
    } else {
        let mut data = more.sub(mask_size)?;
        let m = Rectangle::read(&mut data)?;
        Some(Mask {
            rect: m,
            default: data.byte()?,
            flags: data.byte()?,
        })
    };
    let blends = more.dword()? as usize;
    more.take(blends)?;
    let n = more.byte()? as usize;
    let mut name = String::from_utf8_lossy(more.take(n)?).into_owned();
    more.take((3 - n % 4) % 4)?;
    let mut separator = 0;
    let mut key = String::new();
    while more.data.len() >= 12 {
        let (kind, mut data) = block(&mut more, f.wide, 2)?;
        match &kind {
            b"luni" => {
                let count = data.dword()? as usize;
                check(count <= 4096, "Layer name too long")?;
                let words = data
                    .take(count * 2)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_be_bytes)
                    .collect::<Vec<_>>();
                name = String::from_utf16(&words)
                    .map_err(|_| bad("Invalid Unicode layer name"))?
                    .trim_end_matches(char::from(0))
                    .to_string();
            }
            b"lyid" => {
                let id = data.dword()?;
                if id != 0 {
                    key = format!("psd-{id}")
                }
            }
            b"lsct" | b"lsdk" => separator = data.dword()?,
            b"vmsk" | b"lfx2" | b"lrFX" | b"vstk" => notes.push(format!(
                "Layer '{name}' contains editable effects. Only the raster channels are imported."
            )),
            _ => {}
        }
    }
    if clipped {
        notes.push(format!("Clipped layer '{name}' is imported independently."));
    }
    if separator != 0 && opacity != 255 {
        notes.push(format!(
            "Group '{name}' uses per-layer opacity in the composite preview."
        ));
    }
    Ok(Record {
        rect,
        channels,
        mask,
        separator,
        layer: Layer {
            name,
            key,
            parent: None,
            visible: flags & 2 == 0,
            opacity,
            blend,
            group: separator != 0,
        },
    })
}
fn paint_channel(dst: &mut [u8], samples: &[u8], index: usize, gray: bool) {
    for (pixel, &s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
        if gray && index == 0 {
            pixel[..3].fill(s)
        } else {
            pixel[index] = s
        }
    }
}
fn layer_info(mut data: Reader<'_>, format: Format, out: &mut Artwork) -> Result<()> {
    if data.data.is_empty() {
        return Ok(());
    }
    let count = (data.short()? as i16).unsigned_abs() as usize;
    check(count <= MAX_LAYERS, "Too many Photoshop layers")?;
    let mut budget = Budget::default();
    let mut records = Vec::new();
    for _ in 0..count {
        records.push(record(&mut data, format, &mut out.warnings)?);
    }
    let mut cels = Vec::new();
    let mut groups: Vec<usize> = vec![];
    // Layer records are stored from the back of the stack to the front.
    // Resolve section markers in reverse before decoding channel payloads.
    let mut parents = vec![None; count];
    let mut ids = vec![None; count];
    for i in (0..count).rev() {
        let row = &records[i];
        if row.separator == 3 {
            check(groups.pop().is_some(), "Unbalanced Photoshop folder")?;
            continue;
        }
        parents[i] = groups.last().copied();
        if row.separator == 1 || row.separator == 2 {
            groups.push(i);
        }
    }
    check(groups.is_empty(), "Unclosed Photoshop folder")?;
    for (index, row) in records.into_iter().enumerate() {
        if row.separator != 3 {
            ids[index] = Some(out.layers.len());
            out.layers.push(row.layer);
        }
        let rect = row.rect;
        let n = if rect.size.contains(&0) || row.separator != 0 {
            0
        } else {
            pixels(rect.size)?
        };
        budget.reserve(n * 4)?;
        let mut rgba = vec![255; n * 4];
        let mut present = 0u32;
        let mut mask = None;
        for (id, len) in row.channels {
            let mut plane = data.sub(len)?;
            if n == 0 {
                continue;
            }
            if id == -2 {
                if let Some(m) = row
                    .mask
                    .as_ref()
                    .filter(|v| v.flags & 2 == 0 && !v.rect.size.contains(&0))
                {
                    mask = Some((m, channel(&mut plane, m.rect.size, format, 1)?));
                }
            } else if id == -1 || (id >= 0 && (id as usize) < format.colors) {
                let index = if id == -1 { 3 } else { id as usize };
                let channel = channel(&mut plane, rect.size, format, 1)?;
                paint_channel(&mut rgba, &channel, index, format.colors == 1);
                present |= 1 << index;
            }
        }
        if n == 0 {
            continue;
        }
        if present & 1 == 0 {
            out.warnings
                .push("Layer without raster data omitted from flattened artwork".into());
            continue;
        }
        check(
            format.colors == 1 || present & 7 == 7,
            "Missing Photoshop colour channel",
        )?;
        if let Some((m, values)) = mask {
            for (i, p) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let [x, y] = [i as u32 % rect.size[0], i as u32 / rect.size[0]];
                let location = |k: usize, coord: u32| {
                    i64::from(coord) - i64::from(m.rect.at[k])
                        + if m.flags & 1 == 0 {
                            i64::from(rect.at[k])
                        } else {
                            0
                        }
                };
                let x = location(0, x);
                let y = location(1, y);
                let v = if x >= 0
                    && y >= 0
                    && x < i64::from(m.rect.size[0])
                    && y < i64::from(m.rect.size[1])
                {
                    values[y as usize * m.rect.size[0] as usize + x as usize]
                } else {
                    m.default
                };
                p[3] = ((u16::from(p[3]) * u16::from(if m.flags & 4 != 0 { 255 - v } else { v })
                    + 127)
                    / 255) as u8;
            }
        }
        let layer = ids[index].ok_or_else(|| bad("Invalid section raster"))?;
        cels.push(Cel {
            layer,
            at: rect.at,
            size: rect.size,
            order: layer as i32,
            opacity: 255,
            rgba: rgba.into(),
        });
    }
    for (i, parent) in parents.into_iter().enumerate() {
        if let Some(k) = ids[i] {
            out.layers[k].parent = parent.and_then(|p| ids[p]);
        }
    }
    if !cels.is_empty() {
        out.frames.push(Frame { millis: 100, cels });
    }
    Ok(())
}

pub(super) fn decode(mut r: Reader<'_>) -> Result<Artwork> {
    check(r.take(4)? == b"8BPS", "Missing PSD signature")?;
    let version = r.short()?;
    check(matches!(version, 1 | 2), "Unsupported Photoshop version")?;
    r.take(6)?;
    let planes = r.short()? as usize;
    let (height, width) = (r.dword()?, r.dword()?);
    let size = [width, height];
    let n = pixels(size)?;
    let bytes = match r.short()? {
        8 => 1,
        16 => 2,
        _ => return Err(bad("Only 8-bit or 16-bit raster channels can be imported")),
    };
    let colors = match r.short()? {
        1 => 1,
        3 => 3,
        _ => return Err(bad("Convert Photoshop artwork to grayscale or RGB")),
    };
    check(
        (colors..=56).contains(&planes),
        "Invalid image channel count",
    )?;
    let format = Format {
        wide: version == 2,
        bytes,
        colors,
    };
    for _ in 0..2 {
        let len = r.dword()? as usize;
        r.take(len)?;
    }
    let n_layers = r.length(format.wide)?;
    let mut section = r.sub(n_layers)?;
    let mut out = Artwork {
        size,
        ..Default::default()
    };
    if n_layers > 0 {
        let count = section.length(format.wide)?;
        let mut info = section.sub(count)?;
        if !section.data.is_empty() {
            let skip = section.dword()? as usize;
            section.take(skip)?;
            while section.data.len() >= 12 {
                let (tag, payload) = block(&mut section, format.wide, 4)?;
                if (bytes == 2 && &tag == b"Lr16") || (info.data.is_empty() && &tag == b"Layr") {
                    info = payload;
                }
            }
        }
        layer_info(info, format, &mut out)?;
    }
    if out.frames.is_empty() {
        let planar = channel(&mut r, size, format, planes)?;
        let mut rgba = vec![255; n * 4];
        for (i, v) in planar.chunks_exact(n).enumerate().take(colors + 1) {
            paint_channel(&mut rgba, v, if i == colors { 3 } else { i }, colors == 1);
        }
        out.layers.clear();
        out.layers.push(Layer {
            key: "composite".into(),
            name: "Composite".into(),
            group: false,
            visible: true,
            parent: None,
            opacity: 255,
            blend: Mode::Normal,
        });
        out.frames.push(Frame {
            millis: 100,
            cels: vec![Cel {
                layer: 0,
                at: [0, 0],
                order: 0,
                size,
                opacity: 255,
                rgba: rgba.into(),
            }],
        });
    }
    Ok(out)
}
