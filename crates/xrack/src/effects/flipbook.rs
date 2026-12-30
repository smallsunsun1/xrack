use super::{Picture, Projection, Surface, Usage, data, fx, w};
use crate::game::art2d::{Atlas, Book, Frame};
use std::collections::HashMap;

/// A cooked effect view. Stale graph keys are rejected at installation.
pub struct Flipbook {
    book: Book,
    pages: Vec<Picture>,
    resident: Option<Images>,
}
struct Images {
    device: w::Device,
    pages: Vec<w::TextureView>,
    filter: w::Sampler,
    pipes: HashMap<(w::TextureFormat, u32), w::RenderPipeline>,
}
impl Flipbook {
    pub fn load(
        manifest: &[u8],
        read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        let (book, atlas) = super::load_atlas(manifest, read)?;
        Self::new(book, atlas)
    }
    pub fn new(book: Book, atlas: Atlas) -> Result<Self, String> {
        book.validate()?;
        if book.baked.is_none()
            || atlas.frames != book.sprites
            || atlas.pages.len() != book.pages.len()
        {
            return Err("Expected a matching baked effect and atlas".into());
        }
        let mut pages = vec![];
        for (page, meta) in atlas.pages.into_iter().zip(&book.pages) {
            if page.pixels.size() != meta.size {
                return Err("Baked effect page size mismatch".into());
            }
            pages.push(Picture {
                size: meta.size,
                rgba: page.pixels.into_pixels().into(),
            });
        }
        Ok(Self {
            book,
            pages,
            resident: None,
        })
    }
    pub fn for_graph(&self, graph: &fx::EffectGraph, assets: &super::Assets) -> Result<(), String> {
        let view = self.book.baked.as_ref().ok_or("Missing bake metadata")?;
        let source =
            super::inputs::RasterKeys::new(assets).key(graph.source_key()?, &graph.emitters)?;
        if !self.matches(source) || view.frequency != graph.frequency {
            return Err("Baked view is stale for this effect".into());
        }
        Ok(())
    }
    pub(super) fn matches(&self, key: u64) -> bool {
        self.book
            .baked
            .as_ref()
            .is_some_and(|v| v.source_key == key)
    }
    pub fn frame(&self, tick: u64) -> Option<&Frame> {
        let view = self.book.baked.as_ref()?;
        let index = tick.saturating_sub(view.start) / u64::from(view.stride);
        let clip = self.book.sequences.get("default")?;
        let n = clip.frames.len() as u64;
        let current = if clip.cycles > 0 && index / n >= u64::from(clip.cycles) {
            n - 1
        } else {
            index % n
        };
        let i = clip.frames[current as usize];
        self.book
            .sprites
            .get(&self.book.exposures[i as usize].parts[0].sprite)
    }
    pub fn draw(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        surface: Surface<'_>,
        view: Projection,
        tick: u64,
    ) -> Result<(), String> {
        let meta = self.book.baked.as_ref().ok_or("Missing bake metadata")?;
        let frame = self.frame(tick).ok_or("Missing baked sprite")?;
        let page = frame.page as usize;
        let config = settings(
            device,
            view,
            frame,
            self.pages[page].size,
            meta.pixels_per_unit,
            meta.range,
        )?;
        if self.resident.as_ref().is_none_or(|r| r.device != *device) {
            let pages = self
                .pages
                .iter()
                .map(|p| p.upload(device, queue))
                .collect::<Result<_, _>>()?;
            let filter = device.create_sampler(&w::SamplerDescriptor {
                mag_filter: w::FilterMode::Linear,
                min_filter: w::FilterMode::Linear,
                ..Default::default()
            });
            self.resident = Some(Images {
                device: device.clone(),
                filter,
                pages,
                pipes: HashMap::new(),
            });
        }
        let images = self
            .resident
            .as_mut()
            .ok_or("Failed to load baked textures")?;
        let samples = surface.depth.map_or(0, |p| p.sample_count);
        let pipe = images
            .pipes
            .entry((surface.format, samples))
            .or_insert_with(|| pipeline(device, surface.format, samples));
        let mut entries = vec![
            w::BindGroupEntry {
                binding: 0,
                resource: config.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: w::BindingResource::TextureView(&images.pages[page]),
            },
            w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::Sampler(&images.filter),
            },
        ];
        if let Some(d) = surface.depth {
            entries.push(w::BindGroupEntry {
                binding: 3,
                resource: w::BindingResource::TextureView(d.view),
            });
        }
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Baked effect page"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Baked effect"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: surface.target,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: if surface.clear {
                        w::LoadOp::Clear(w::Color::TRANSPARENT)
                    } else {
                        w::LoadOp::Load
                    },
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = surface.scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..6, 0..1);
        Ok(())
    }
}
fn settings(
    d: &w::Device,
    view: Projection,
    f: &Frame,
    size: [u32; 2],
    pixels: f32,
    range: f32,
) -> Result<w::Buffer, String> {
    let [x, y, z] = view.origin;
    let mut words = view
        .clip
        .map(|r| r[0] * x + r[1] * y + r[2] * z + r[3])
        .to_vec();
    let extent = |i: usize| {
        view.clip[i][..3].iter().map(|k| k * k).sum::<f32>().sqrt() * view.scale / pixels
    };
    let sx = extent(0);
    let sy = -extent(1);
    let [w, h] = f.source_size();
    words.extend([
        (f.trim[0] as f32 - f.pivot[0]) * sx,
        (f.trim[1] as f32 - f.pivot[1]) * sy,
        w as f32 * sx,
        h as f32 * sy,
    ]);
    let [a, b] = f.trim.map(|v| v as f32);
    let top = f.uv([a, b], size);
    let right = f.uv([a + w as f32, b], size);
    let bottom = f.uv([a, b + h as f32], size);
    words.extend([top[0], top[1], right[0] - top[0], right[1] - top[1]]);
    words.extend([bottom[0] - top[0], bottom[1] - top[1], range, 0.]);
    words.extend([
        if view.reverse_depth { 1. } else { 0. },
        view.softness,
        0.,
        0.,
    ]);
    if !words.iter().all(|v| v.is_finite()) {
        return Err("Invalid baked effect projection".into());
    }
    Ok(data(
        d,
        "Baked view",
        &words.into_iter().map(f32::to_bits).collect::<Vec<_>>(),
        Usage::UNIFORM,
    ))
}
fn pipeline(d: &w::Device, format: w::TextureFormat, samples: u32) -> w::RenderPipeline {
    let mut source = include_str!("flipbook.wgsl").to_string();
    if samples != 0 {
        let ty = if samples > 1 {
            "texture_depth_multisampled_2d"
        } else {
            "texture_depth_2d"
        };
        source = source.replace(
            "// DEPTH",
            &format!("@group(0) @binding(3) var opaque:{ty};"),
        );
        source=source.replace("// VISIBILITY",&format!(r#"
            visibility=0.;
            let p=clamp(vec2i(v.p.xy),vec2i(0),vec2i(textureDimensions(opaque))-1);
            for(var i=0i;i<{samples};i++){{
                let z=textureLoad(opaque,p,i);
                let gap=select(z-v.p.z,v.p.z-z,params.depth.x>0.);
                visibility+=select(clamp(gap/max(1e-8,params.depth.y),0.,1.),step(0.,gap),params.depth.y<=0.)/{samples}.;
            }}"#));
    }
    let shader = d.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Portable effect"),
        source: w::ShaderSource::Wgsl(source.into()),
    });
    d.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("Flipbook"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vertex_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fragment_main"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
