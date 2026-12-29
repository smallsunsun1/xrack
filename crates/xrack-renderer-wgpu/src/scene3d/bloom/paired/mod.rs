//! Share the HDR footprint across two different highlight functions. The
//! original filters still own all arithmetic, including odd-size sampling.
use super::*;
use crate::rdg::{FragmentGraph, FusedFragment};
use crate::specialization::{Family, Stage};
use std::sync::OnceLock;
mod layout;
use layout::{Key, Layout, Op};

fn generate() -> Result<FusedFragment, String> {
    let library = concat!(
        include_str!("../../bloom.wgsl"),
        r#"
@group(0) @binding(3) var<uniform> flare_options: HighlightOptions;
fn highlight_active() -> bool { return true; }
fn flare_color(s: HighlightSamples) -> vec4f {
    return highlight_average(s, flare_options);
}
"#
    );
    let mut g = FragmentGraph::default();
    let enabled = g.call("highlight_active", &[])?;
    let coords = [g.position(), g.uv()];
    for name in ["bloom_color", "flare_color"] {
        let samples = g.call("highlight_samples", &coords)?;
        let color = g.call(name, &[samples])?;
        g.output(enabled, color)?;
    }
    g.compile(library, "extract_pair", 2)
}

fn shader() -> Option<&'static FusedFragment> {
    static MODULE: OnceLock<Option<FusedFragment>> = OnceLock::new();
    MODULE
        .get_or_init(|| match generate() {
            Ok(v) => Some(v),
            Err(error) => {
                tracing::debug!(%error, "unable to fuse bloom and flare samples");
                None
            }
        })
        .as_ref()
}

struct Inputs {
    source: wgpu::TextureView,
    settings: [[[f32; 4]; 2]; 2],
    shared: wgpu::BindGroup,
    separate: [wgpu::BindGroup; 2],
}

struct Image {
    view: wgpu::TextureView,
    bindings: [Option<wgpu::BindGroup>; 4],
}

#[derive(Default)]
struct Pool {
    images: Vec<Image>,
    // A display may still own last frame's two half-resolution images.
    spare: [Option<Image>; 2],
}
impl Pool {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        layout: &Layout,
        leases: &DisplayLeases,
    ) -> [u64; 2] {
        let mut allocations = [0; 2];
        self.images.truncate(layout.slots.len());
        for (i, &(size, branch)) in layout.slots.iter().enumerate() {
            let available = |img: &Image| {
                let t = img.view.texture();
                size == [t.width(), t.height()] && !leases.contains(&img.view)
            };
            if self.images.get(i).is_some_and(available) {
                continue;
            }
            let head = layout.heads[branch] == i;
            let image = if head && self.spare[branch].as_ref().is_some_and(available) {
                self.spare[branch].take()
            } else {
                None
            }
            .unwrap_or_else(|| {
                allocations[branch] += 1;
                Image {
                    view: attachment_view(
                        device,
                        size,
                        HDR_FORMAT,
                        1,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        "XRack bloom graph",
                    ),
                    bindings: Default::default(),
                }
            });
            if let Some(current) = self.images.get_mut(i) {
                let old = std::mem::replace(current, image);
                if head && leases.contains(&old.view) {
                    self.spare[branch] = Some(old);
                }
            } else {
                self.images.push(image);
            }
        }
        allocations
    }
}

pub(super) struct Program {
    extract: Filter,
    inputs: Option<Inputs>,
    layouts: VecDeque<Layout>,
    pool: Pool,
}

impl Program {
    fn new(device: &wgpu::Device, module: &FusedFragment) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack bloom + flare samples"),
            source: wgpu::ShaderSource::Wgsl(module.source.as_str().into()),
        });
        Self {
            extract: Filter::pipeline(
                device,
                &shader,
                "extract_pair",
                false,
                "XRack bloom + flare extraction",
                2,
            ),
            inputs: None,
            layouts: VecDeque::new(),
            pool: Pool::default(),
        }
    }

    fn inputs(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        split: &Filter,
        settings: [[[f32; 4]; 2]; 2],
    ) {
        if self
            .inputs
            .as_ref()
            .is_some_and(|v| v.source == *source && v.settings == settings)
        {
            return;
        }
        let buffers = settings.map(|rows| {
            let mut bytes = Vec::with_capacity(32);
            for row in rows {
                append_floats(&mut bytes, row);
            }
            buffer(
                device,
                "XRack highlight parameters",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            )
        });
        self.inputs = Some(Inputs {
            source: source.clone(),
            settings,
            shared: self
                .extract
                .bind_inputs(device, source, sampler, &buffers.each_ref()),
            separate: buffers
                .each_ref()
                .map(|v| split.bind(device, source, sampler, Some(v))),
        });
    }
}

impl Bloom {
    pub(super) fn paired(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: [u32; 2],
        settings: [HighlightSettings; 2],
        leases: &DisplayLeases,
    ) -> Option<[BloomOutput; 2]> {
        #[cfg(test)]
        if self.force_shared == Some(false) {
            return None;
        }
        let texture = source.texture();
        if !crate::rdg::adaptive()
            || settings[0].uniforms() == settings[1].uniforms()
            || texture.format() != HDR_FORMAT
            || texture.sample_count() != 1
            || texture.mip_level_count() != 1
            || size != [texture.width(), texture.height()]
            || device.limits().max_color_attachments < 2
            || device.limits().max_color_attachment_bytes_per_sample < 16
        {
            return None;
        }
        // A caller explicitly requesting the XRS tile implementation owns
        // the prefix. Never collect a second timing ticket for its passes.
        #[cfg(xrg_experiment)]
        {
            static EXPLICIT: OnceLock<bool> = OnceLock::new();
            if *EXPLICIT.get_or_init(|| std::env::var_os("XRACK_XRG_BLOOM").is_some())
                && self
                    .tiles
                    .as_ref()
                    .is_some_and(|tiles| tiles.eligible(size))
            {
                return None;
            }
        }
        let module = shader()?;
        let key = Key {
            size,
            masks: settings.map(|v| v.mask),
            high: settings.map(|v| v.quality),
        };
        let program = self
            .paired
            .get_or_insert_with(|| Program::new(device, module));
        program.inputs(
            device,
            source,
            &self.sampler,
            &self.extract,
            settings.map(HighlightSettings::uniforms),
        );
        let inputs = program.inputs.as_ref()?;
        #[cfg(test)]
        let forced = self.force_shared;
        #[cfg(not(test))]
        let forced: Option<bool> = None;
        let choice = if forced.is_none() {
            Family::new(
                "HDR sample sharing",
                1,
                ("one MRT", true),
                ("two draws", false),
            )
            .measure_stage(
                Stage::Highlights,
                size,
                (key, settings.map(|v| v.per_channel)),
                [1, 2, 0],
            )
        } else {
            None
        };
        let fused = forced
            .or_else(|| choice.as_ref().map(|v| v.value))
            .unwrap_or(true);
        let idx = if let Some(idx) = program
            .layouts
            .iter()
            .position(|v| v.key == key && v.fused == fused)
        {
            idx
        } else {
            let layout = Layout::build(&module.interface, key, fused)
                .map_err(|error| {
                    tracing::debug!(%error,"unsupported highlight graph");
                })
                .ok()?;
            program.layouts.truncate(7);
            program.layouts.push_front(layout);
            0
        };
        let layout = &program.layouts[idx];
        crate::rdg::observe("bloom and flare", &layout.plan);
        let allocations = program.pool.prepare(device, layout, leases);
        let images = &mut program.pool.images;
        let targets = layout.heads.map(|i| images[i].view.clone());
        if fused {
            program
                .extract
                .draw_targets(encoder, targets.each_ref(), &inputs.shared);
        } else {
            for (view, binding) in targets.iter().zip(&inputs.separate) {
                self.extract.draw(encoder, view, binding);
            }
        }
        if let Some(probe) = choice.and_then(|v| v.probe) {
            probe.finish(encoder);
        }
        for step in &layout.steps {
            let filter = match step.op {
                Op::Reduce => &self.reduce,
                Op::High => self.reduce_high.get_or_insert_with(|| {
                    Filter::new(
                        device,
                        &self.shader,
                        "reduce_high",
                        false,
                        "XRack 3D bloom filter",
                    )
                }),
                Op::Blend => &self.expand,
                Op::Replace => self.replace.get_or_insert_with(|| {
                    Filter::new(
                        device,
                        &self.shader,
                        "expand_only",
                        false,
                        "XRack 3D bloom filter",
                    )
                }),
            };
            let Ok([src, dst]) = images.get_disjoint_mut([step.input, step.target]) else {
                unreachable!("validated highlight pass must use distinct live slots");
            };
            let binding = src.bindings[step.op as usize]
                .get_or_insert_with(|| filter.bind(device, &src.view, &self.sampler, None));
            filter.draw(encoder, &dst.view, binding);
        }
        let output = |i: usize, view| BloomOutput {
            view,
            shared: fused,
            passes: layout.passes[i],
            pixels: layout.pixels[i],
            allocations: allocations[i],
        };
        let [glow, flare] = targets;
        Some([output(0, glow), output(1, flare)])
    }
}
