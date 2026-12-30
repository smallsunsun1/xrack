use super::*;
use std::io::Write;

fn zip(data: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}
fn count(b: &mut Vec<u8>, wide: bool, n: usize) {
    if wide {
        b.extend((n as u64).to_be_bytes());
    } else {
        b.extend((n as u32).to_be_bytes());
    }
}
fn psd(wide: bool, depth: u16) -> Vec<u8> {
    let mut b = b"8BPS".to_vec();
    b.extend(if wide { 2u16 } else { 1u16 }.to_be_bytes());
    b.extend([0; 6]);
    b.extend(4u16.to_be_bytes());
    for x in [1u32, 2] {
        b.extend(x.to_be_bytes());
    }
    b.extend(depth.to_be_bytes());
    b.extend(3u16.to_be_bytes());
    b.extend([0; 8]);
    let mut info = (-1i16).to_be_bytes().to_vec();
    for x in [0i32, -1, 1, 1] {
        info.extend(x.to_be_bytes());
    }
    info.extend(4u16.to_be_bytes());
    let mut channels = vec![];
    for (id, code, first, second) in [
        (0i16, 0u16, 3u8, 134u8),
        (1, 1, 23, 19),
        (2, 2, 255, 17),
        (-1, 3, 12, 157),
    ] {
        let mut channel = code.to_be_bytes().to_vec();
        let delta = if code == 3 {
            second.wrapping_sub(first)
        } else {
            second
        };
        let raw = if depth == 8 {
            vec![first, delta]
        } else {
            vec![first, first, delta, delta]
        };
        match code {
            0 => channel.extend(&raw),
            1 => {
                if wide {
                    count(&mut channel, false, raw.len() + 1)
                } else {
                    channel.extend(((raw.len() + 1) as u16).to_be_bytes());
                }
                channel.push(raw.len() as u8 - 1);
                channel.extend(raw);
            }
            _ => channel.extend(zip(&raw)),
        }
        info.extend(id.to_be_bytes());
        count(&mut info, wide, channel.len());
        channels.extend(channel);
    }
    info.extend(b"8BIMnorm");
    info.extend([255, 0, 0, 0]);
    let mut extra = vec![0; 8];
    extra.extend(b"\x03Fin8BIMlyid");
    extra.extend(4u32.to_be_bytes());
    extra.extend(71u32.to_be_bytes());
    count(&mut info, false, extra.len());
    info.extend(extra);
    info.extend(channels);
    if info.len() % 2 != 0 {
        info.push(0);
    }
    let mut section = vec![];
    if depth == 16 {
        count(&mut section, wide, 0);
        section.extend([0; 4]);
        section.extend(b"8BIMLr16");
        count(&mut section, wide, info.len());
        section.extend(info);
    } else {
        count(&mut section, wide, info.len());
        section.extend(info);
        section.extend([0; 4]);
    }
    count(&mut b, wide, section.len());
    b.extend(section);
    b
}

#[test]
fn reads_cropped_raster_layers_and_four_channel_encodings() {
    for wide in [false, true] {
        for depth in [8, 16] {
            let bytes = psd(wide, depth);
            let img = Artwork::decode(&bytes).unwrap();
            assert_eq!(img.layers[0].key, "psd-71");
            assert_eq!(&img.layers[0].name, "Fin");
            assert_eq!(
                &*img.frames[0].cels[0].rgba,
                &[3, 23, 255, 12, 134, 19, 17, 157]
            );
            assert_eq!(img.composite(0).unwrap(), [134, 19, 17, 157, 0, 0, 0, 0]);
            for len in 0..bytes.len() {
                assert!(Artwork::decode(&bytes[..len]).is_err());
            }
        }
    }
}

fn ase_frame(b: &mut Vec<u8>, chunks: Vec<(u16, Vec<u8>)>) {
    let mut frame = vec![0, 0, 0, 0, 0xfa, 0xf1, 0xff, 0xff, 46, 0, 0, 0];
    frame.extend((chunks.len() as u32).to_le_bytes());
    for (kind, payload) in chunks {
        frame.extend((payload.len() as u32 + 6).to_le_bytes());
        frame.extend(kind.to_le_bytes());
        frame.extend(payload);
    }
    let size = frame.len() as u32;
    frame[..4].copy_from_slice(&size.to_le_bytes());
    b.extend(frame);
}

fn ase(depth: u8) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, 0xe0, 0xa5, 2, 0, 2, 0, 1, 0, depth, 0, 5];
    b.resize(128, 0);
    let mut layer = vec![0; 16];
    layer[0] = 1;
    layer[12] = 200;
    layer.extend(b"\x04\x00wing");
    layer.extend([0xab; 16]);
    let mut cel = vec![0; 16];
    cel[6] = 255;
    cel[7] = 2;
    cel.extend([1, 0, 1, 0]);
    let color = [24, 56, 72, 255];
    cel.extend(zip(if depth == 8 { &[1u8][..] } else { &color }));
    let mut tags = vec![0; 10];
    tags[0] = 1;
    tags.extend([0, 0, 1, 0, 2, 4, 0]);
    tags.extend([0; 10]);
    tags.extend(b"\x03\x00fly");
    let mut slices = vec![0; 12];
    slices[0] = 1;
    slices[4] = 2;
    slices.extend(b"\x03\x00tip");
    for x in [0i32, 0, 0, 2, 1, 1, -1] {
        slices.extend(x.to_le_bytes());
    }
    let mut palette = vec![0; 20];
    palette[0] = 2;
    palette[4] = 1;
    palette[8] = 1;
    palette.extend([0, 0]);
    palette.extend(color);
    ase_frame(
        &mut b,
        vec![
            (0x2004, layer),
            (0x2005, cel),
            (0x2018, tags),
            (0x2022, slices),
            (0x2019, palette.clone()),
        ],
    );
    let mut link = vec![0; 18];
    link[2] = 1;
    link[6] = 255;
    link[7] = 1;
    palette[22] = 91;
    ase_frame(&mut b, vec![(0x2005, link), (0x2019, palette)]);
    let size = b.len() as u32;
    b[..4].copy_from_slice(&size.to_le_bytes());
    b
}
#[test]
fn linked_cels_preserve_timing_tags_pivots_and_frame_palettes() {
    for depth in [8, 32] {
        let src = ase(depth);
        let image = Artwork::decode(&src).unwrap();
        assert_eq!(image.layers[0].key, format!("ase-{}", "ab".repeat(16)));
        assert_eq!(image.frames[1].millis, 46);
        assert_eq!(image.tags[0].name, "fly");
        assert_eq!(image.tags[0].direction, Direction::PingPong);
        assert_eq!(image.slices[0].pivot, Some([1, -1]));
        assert_eq!(image.composite(0).unwrap(), [24, 56, 72, 200, 0, 0, 0, 0]);
        assert_eq!(
            image.composite(1).unwrap(),
            [0, 0, 0, 0, if depth == 8 { 91 } else { 24 }, 56, 72, 200]
        );
        if depth == 32 {
            assert!(Arc::ptr_eq(
                &image.frames[0].cels[0].rgba,
                &image.frames[1].cels[0].rgba
            ));
        }
        for len in 128..src.len() {
            let mut bad = src[..len].to_vec();
            bad[..4].copy_from_slice(&(len as u32).to_le_bytes());
            assert!(Artwork::decode(&bad).is_err());
        }
    }
}
#[test]
fn rejects_bad_dimensions_broken_streams_and_overruns() {
    let mut src = ase(32);
    src[8..12].fill(255);
    assert!(Artwork::decode(&src).is_err());
    let data = zip(&[7; 1024]);
    assert!(inflate(&data, 1023).is_err());
    assert!(inflate(&data[..data.len() - 1], 1024).is_err());
    let mut src = psd(true, 8);
    src[34..42].fill(255);
    assert!(Artwork::decode(&src).is_err());
}

fn tilemap(last: u32) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, 0xe0, 0xa5, 1, 0, 8, 0, 2, 0, 32, 0, 1];
    b.resize(128, 0);
    let mut layer = vec![0; 16];
    layer[0] = 1;
    layer[2] = 2;
    layer[12] = 255;
    layer.extend(b"\x03\x00map");
    layer.extend(7u32.to_le_bytes());
    let mut cel = vec![0; 16];
    cel[6] = 255;
    cel[7] = 3;
    cel.extend([4, 0, 1, 0, 32, 0]);
    for n in [0x1fff_ffffu32, 0x8000_0000, 0x4000_0000, 0x2000_0000] {
        cel.extend(n.to_le_bytes());
    }
    cel.extend([0; 10]);
    let values = [1u32, 0, 0x8000_0001, last];
    cel.extend(zip(&values
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>()));
    let mut set = Vec::new();
    for n in [7u32, 6, 2] {
        set.extend(n.to_le_bytes());
    }
    set.extend([2, 0, 2, 0]);
    set.extend([0; 16]);
    set.extend(b"\x03\x00sea");
    let mut pixels = vec![0; 16];
    for r in 1..=4 {
        pixels.extend([r, 55, 23, 255]);
    }
    let data = zip(&pixels);
    set.extend((data.len() as u32).to_le_bytes());
    set.extend(data);
    ase_frame(&mut b, vec![(0x2004, layer), (0x2005, cel), (0x2023, set)]);
    let n = b.len() as u32;
    b[..4].copy_from_slice(&n.to_le_bytes());
    b
}
#[test]
fn embedded_aseprite_tiles_flip_transpose_and_skip_empty_cells() {
    let src = tilemap(0x20000001);
    let image = Artwork::decode(&src).unwrap().composite(0).unwrap();
    let values = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[0])
        .collect::<Vec<_>>();
    assert_eq!(values, [1, 2, 0, 0, 2, 1, 1, 3, 3, 4, 0, 0, 4, 3, 2, 4]);
    assert!(Artwork::decode(&tilemap(2)).is_err());
}
#[test]
fn equal_effective_z_orders_use_relative_z_as_the_tie_breaker() {
    let mut b = vec![0, 0, 0, 0, 0xe0, 0xa5, 1, 0, 1, 0, 1, 0, 32, 0, 1];
    b.resize(128, 0);
    let mut layers = vec![];
    for i in 0..2 {
        let mut layer = vec![0; 16];
        layer[0] = 1;
        layer[12] = 255;
        layer.extend([1, 0, b'A' + i]);
        layers.push((0x2004, layer));
    }
    for i in 0..2 {
        let mut cel = vec![0; 16];
        cel[0] = i;
        cel[6] = 255;
        cel[9] = 1 - i;
        cel.extend([1, 0, 1, 0, 255 * i, 0, 255 * (1 - i), 255]);
        layers.push((0x2005, cel));
    }
    ase_frame(&mut b, layers);
    let n = b.len() as u32;
    b[..4].copy_from_slice(&n.to_le_bytes());
    let source = Artwork::decode(&b).unwrap();
    assert_eq!(source.frames[0].cels[0].layer, 1);
    assert_eq!(source.composite(0).unwrap(), [0, 0, 255, 255]);
}
