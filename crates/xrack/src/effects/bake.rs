//! Offline effect baking. Readback only happens here and during explicit
//! inspection. Publish the returned atlas pages as external sRGB textures.
use super::{Assets, Painter, Projection, Surface, Upload, fx, w};
use crate::game::art2d::{
    Atlas, AtlasSettings, BakedView, Blend, Book, Exposure, Image, Part, Sequence, SheetPage,
    SpriteInput,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
};

#[derive(Clone, Copy, Debug)]
pub struct BakeSettings {
    pub size: [u32; 2],
    pub start: u64,
    pub frames: u32,
    pub stride: u32,
    pub pixels_per_unit: f32,
    /// Linear RGB range to preserve when converting to ordinary sRGB PNG.
    pub range: f32,
    pub cycles: u32,
    pub atlas: AtlasSettings,
}
impl Default for BakeSettings {
    fn default() -> Self {
        Self {
            size: [256, 256],
            start: 0,
            frames: 32,
            stride: 2,
            pixels_per_unit: 48.,
            range: 4.,
            cycles: 0,
            atlas: AtlasSettings::default(),
        }
    }
}

pub struct Baker {
    device: w::Device,
    queue: w::Queue,
    painter: Painter,
    inputs: super::inputs::RasterKeys,
}
impl Baker {
    pub fn new(device: &w::Device, queue: &w::Queue, assets: &Assets) -> Result<Self, String> {
        let mut painter = Painter::new(device);
        assets.install(&mut painter, device, queue)?;
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            inputs: super::inputs::RasterKeys::new(assets),
            painter,
        })
    }
    /// Render a committed graph state at any camera. Rows are unpadded,
    /// linear HDR is unpremultiplied and output alpha remains linear.
    pub fn image(
        &mut self,
        state: &fx::Instance,
        size: [u32; 2],
        view: Projection,
        range: f32,
    ) -> Result<Image, String> {
        let [width, height] = size;
        let d = &self.device;
        let n = Image::byte_count(size)?;
        if !(1.0..=65504.).contains(&range)
            || width.max(height) > d.limits().max_texture_dimension_2d
        {
            return Err("Invalid bake dimensions or radiance range".into());
        }
        let format = w::TextureFormat::Rgba16Float;
        let row = (width * 8).div_ceil(256) * 256;
        let len = u64::from(row) * u64::from(height);
        if len > d.limits().max_buffer_size {
            return Err("Bake readback exceeds device buffer size".into());
        }
        let texture = d.create_texture(&w::TextureDescriptor {
            label: Some("Effect bake"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out = d.create_buffer(&w::BufferDescriptor {
            label: Some("Baked pixels"),
            size: len,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let upload = Upload::new(d, state)?;
        let mut commands = d.create_command_encoder(&Default::default());
        self.painter.draw(
            &mut commands,
            upload.streams(state),
            Surface {
                target: &texture.create_view(&Default::default()),
                format,
                size,
                scissor: None,
                depth: None,
                clear: true,
            },
            view,
        )?;
        commands.copy_texture_to_buffer(
            texture.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &out,
                layout: w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        self.queue.submit([commands.finish()]);
        let (tx, rx) = mpsc::channel();
        out.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(w::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let bytes = out
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        let mut rgba = Vec::with_capacity(n);
        for line in bytes.chunks_exact(row as usize) {
            for p in line[..width as usize * 8].as_chunks::<8>().0 {
                let [r, g, b, a] =
                    std::array::from_fn(|i| linear(u16::from_le_bytes([p[2 * i], p[2 * i + 1]])));
                let alpha = a.clamp(0., 1.);
                let scale = 1. / (range * alpha.max(1e-7));
                rgba.extend([r, g, b].map(|c| srgb(c * scale)));
                rgba.push((alpha * 255.).round() as u8);
            }
        }
        drop(bytes);
        out.unmap();
        Image::new(size, rgba)
    }
    /// Evaluate at exact graph ticks. The callback receives every intervening
    /// tick so one-shot inputs, interaction and subemitters survive frame skips.
    pub fn flipbook(
        &mut self,
        program: Arc<fx::Compiled>,
        s: BakeSettings,
        mut input: impl FnMut(u64, &mut fx::Instance) -> Result<(), String>,
    ) -> Result<(Book, Atlas), String> {
        let bytes = Image::byte_count(s.size)?;
        if !(1..=8192).contains(&s.frames)
            || s.stride == 0
            || !(0.001..=1e5).contains(&s.pixels_per_unit)
            || s.start
                .saturating_add(u64::from(s.frames) * u64::from(s.stride))
                > 1_000_000
            || bytes.saturating_mul(s.frames as usize) > 256 << 20
        {
            return Err("Invalid or oversized flipbook request".into());
        }
        let source_key = self.inputs.key(
            program.source_key,
            program.emitters.iter().map(|emitter| &emitter.layer),
        )?;
        let [w, h] = s.size.map(|n| n as f32);
        let view = Projection::centered(program.space, w, h, s.pixels_per_unit);
        let mut state = program.instance();
        let mut sprites = Vec::new();
        let mut exposures = Vec::new();
        let time = |index: u32| {
            (u64::from(index) * 1000 * u64::from(s.stride)).div_ceil(u64::from(program.frequency))
        };
        for i in 0..s.frames {
            let tick = s.start + u64::from(i) * u64::from(s.stride);
            while state.tick() < tick {
                input(state.tick(), &mut state)?;
                state.step();
            }
            let image = self.image(&state, s.size, view, s.range)?;
            let key = format!("frame-{i:04}");
            let mut sprite = SpriteInput::centered(&key, image);
            sprite.collision = Some(vec![]);
            sprites.push(sprite);
            let part = Part {
                layer: "effect".into(),
                sprite: key,
                origin: [0.; 2],
                opacity: 1.,
                blend: Blend::Alpha,
            };
            exposures.push(Exposure {
                parts: vec![part],
                guides: BTreeMap::new(),
                millis: (time(i + 1) - time(i)) as u32,
            });
        }
        let atlas = Atlas::pack(&sprites, s.atlas)?;
        let seq = Sequence {
            frames: (0..s.frames).collect(),
            cycles: s.cycles,
        };
        let info = BakedView {
            source_key,
            pixels_per_unit: s.pixels_per_unit,
            range: s.range,
            frequency: program.frequency,
            stride: s.stride,
            start: s.start,
        };
        let book = Book {
            materials: Default::default(),
            wardrobes: BTreeMap::new(),
            baked: Some(info),
            canvas: s.size,
            pages: atlas
                .pages
                .iter()
                .enumerate()
                .map(|(i, p)| SheetPage {
                    file: format!("page-{i}.png"),
                    size: p.pixels.size(),
                })
                .collect(),
            sprites: atlas.frames.clone(),
            exposures,
            sequences: [("default".into(), seq)].into(),
            rigs: BTreeMap::new(),
        };
        book.validate()?;
        Ok((book, atlas))
    }
}
fn linear(bits: u16) -> f32 {
    let exponent = (bits >> 10) & 31;
    let mantissa = u32::from(bits & 1023);
    if bits & 0x8000 != 0 {
        return 0.;
    }
    match exponent {
        0 => mantissa as f32 / 16_777_216.,
        31 => {
            if mantissa == 0 {
                65504.
            } else {
                0.
            }
        }
        n => f32::from_bits((u32::from(n) + 112) << 23 | mantissa << 13),
    }
}
fn srgb(v: f32) -> u8 {
    let x = v.clamp(0., 1.);
    let mapped = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (mapped * 255.).round() as u8
}
