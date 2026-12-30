//! Capture immutable effect declarations for XRG. Parameter identity
//! includes the exact host values and the positions of unused bindings.
use super::*;

#[derive(Hash, PartialEq, Eq)]
struct Kernel<'a> {
    source: &'a str,
    strength: u32,
    parameters: [u32; 3],
    reads_original: bool,
    // Include holes in the binding table, not just resolved image IDs.
    buffers: Vec<(BufferSampling, bool)>,
}

type Image = ([u32; 2], wgpu::TextureFormat);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Node {
    pub kernel: u32,
    pub storage: u32,
    pub inputs: Vec<usize>,
    pub texture: Image,
}
#[derive(PartialEq, Eq)]
pub(super) struct Shape(pub Vec<Node>);

impl Shape {
    pub fn describe(list: &EffectList<'_>, size: [u32; 2], formats: OutputFormats) -> Option<Self> {
        let chain = list.chain?;
        if chain.passes().len() < 2
            || !chain.history_writers().is_empty()
            || chain.uses_effect_clock()
        {
            return None;
        }
        let mut kernels = HashMap::new();
        let mut classes = HashMap::new();
        let mut passes = Vec::with_capacity(chain.passes().len());
        for (index, p) in list.passes().enumerate() {
            if p.depth
                || p.surface
                || p.uniforms.is_some()
                || needs_effect_camera(p.source)
                || has_effect_vertex(p.source)
            {
                return None;
            }
            let route = chain.route(index);
            let input = match route.map(|r| r.input).unwrap_or(Input::Previous) {
                Input::Previous => index.checked_sub(1),
                Input::Original => None,
                Input::Named(id) => Some(id),
            };
            let mut inputs: Vec<_> = input.into_iter().collect();
            let mut buffers = Vec::new();
            if let Some(route) = route {
                for b in &route.buffers {
                    let present = match b.source.as_ref() {
                        Some(BufferSource::Current(id)) => {
                            inputs.push(*id);
                            true
                        }
                        None => false,
                        _ => return None,
                    };
                    buffers.push((b.sampling, present));
                }
            }
            if inputs.iter().any(|&i| i >= index) {
                return None;
            }
            let kernel = Kernel {
                source: p.source,
                strength: p.strength.to_bits(),
                parameters: p.parameters.map(f32::to_bits),
                reads_original: input.is_none(),
                buffers,
            };
            let texture = (effect_size(size, p.scale), formats.sampled(p.format));
            let next = u32::try_from(index + 1).ok()?;
            // Intern exact values locally, including bitwise float identity.
            // The cache only needs the partition into equivalence classes.
            passes.push(Node {
                kernel: *kernels.entry(kernel).or_insert(next),
                storage: *classes.entry(texture).or_insert(next),
                inputs,
                texture,
            });
        }
        Some(Self(passes))
    }
}
