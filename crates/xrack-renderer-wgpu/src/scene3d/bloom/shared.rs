//! Factor the common extract/reduce prefix of two different HDR effects.
//! A retained display can keep either reconstructed output alive.
use super::*;

pub(super) struct Scratch {
    pub(super) view: wgpu::TextureView,
    input: wgpu::BindGroup,
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    masks: [u8; 2],
    quality: [bool; 2],
    same_extract: bool,
}
pub(super) struct Plan {
    shape: Shape,
    shared: bool,
}

fn compatible(a: HighlightSettings, b: HighlightSettings) -> bool {
    let dense = |s: HighlightSettings| s.mask != 0 && s.mask & s.mask.wrapping_add(1) == 0;
    if a.levels() == b.levels() || !dense(a) || !dense(b) {
        return false;
    }
    common_prefix(a, b).unwrap_or(false)
}

fn prefix_plan<T>(
    a: HighlightSettings,
    b: HighlightSettings,
    finish: impl FnOnce(
        &crate::rdg::CommonGraph<Prefix, usize>,
        &[crate::rdg::ValueId],
        &[crate::rdg::ValueId],
        &[crate::rdg::ValueId],
    ) -> Result<T, String>,
) -> Result<T, String> {
    let mut graph = crate::rdg::CommonGraph::default();
    let hdr = graph.import(0);
    let mut chain = |s: HighlightSettings| -> Result<Vec<_>, String> {
        let mut input = hdr;
        let mut path = Vec::new();
        for i in 0..s.levels() {
            let op = if i == 0 {
                Prefix::Extract(s.uniforms().map(|v| v.map(f32::to_bits)))
            } else {
                Prefix::Reduce(s.quality)
            };
            input = graph.pure(op, i + 1, &[input])?;
            path.push(input);
        }
        Ok(path)
    };
    let (left, right) = (chain(a)?, chain(b)?);
    let roots = [
        *left.last().ok_or("empty bloom")?,
        *right.last().ok_or("empty flare")?,
    ];
    finish(&graph, &roots, &left, &right)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Prefix {
    Extract([[u32; 4]; 2]),
    Reduce(bool),
}
fn common_prefix(a: HighlightSettings, b: HighlightSettings) -> Result<bool, String> {
    prefix_plan(a, b, |graph, outputs, left, right| {
        let plan = graph.compile(outputs)?;
        Ok(left.iter().zip(right).all(|(&x, &y)| plan.shared(x, y)))
    })
}

#[cfg(xrg_live)]
pub(in crate::scene3d) fn bake_expressions() -> Result<Vec<crate::rdg::Frozen>, String> {
    let mut result = vec![paired::description()?.bake()?];
    // The signature captures equality, including the processing mode and
    // exact extraction uniforms. Only equal prefixes can share resources.
    for a in 1..=MAX_LEVELS {
        for b in 1..=MAX_LEVELS {
            if a != b {
                result.push(prefix_plan(
                    HighlightSettings::new(1., a),
                    HighlightSettings::new(1., b),
                    |g, out, _, _| g.bake(out),
                )?);
            }
        }
    }
    Ok(result)
}

impl Bloom {
    fn common(&mut self, a: HighlightSettings, b: HighlightSettings) -> bool {
        // Plans depend on equality of the two extraction keys, not their
        // absolute values. Animated thresholds need no recompilation.
        let bits = |s: HighlightSettings| s.uniforms().map(|v| v.map(f32::to_bits));
        let shape = Shape {
            masks: [a.mask, b.mask],
            quality: [a.quality, b.quality],
            same_extract: bits(a) == bits(b),
        };
        if let Some(p) = &self.shared_plan
            && p.shape == shape
        {
            return p.shared;
        }
        let shared = compatible(a, b);
        self.shared_plan = Some(Plan { shape, shared });
        shared
    }
    pub(in crate::scene3d) fn highlights(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: [u32; 2],
        glow: HighlightSettings,
        flare: Option<HighlightSettings>,
        leases: &DisplayLeases,
        lighting: Option<&super::super::screen_lighting::Released<'_>>,
        retained: bool,
        deferred: Option<&mut Vec<BloomDraw>>,
    ) -> (Option<BloomOutput>, Option<BloomOutput>) {
        if let Some(f) = flare
            && let Some([a, b]) = self.paired(
                device,
                encoder,
                source,
                size,
                [glow, f],
                leases,
                lighting,
                retained,
            )
        {
            return (Some(a), Some(b));
        }
        if let Some(f) = flare
            && self.common(glow, f)
            && source.texture().format() == HDR_FORMAT
            && size == [source.texture().width(), source.texture().height()]
            && crate::rdg::adaptive()
            && self.share(size, glow, f)
        {
            let reverse = f.levels() > glow.levels();
            let (long, short) = if reverse { (f, glow) } else { (glow, f) };
            let Some((a, b)) = self.pyramid(
                device,
                encoder,
                source,
                size,
                long,
                (leases, None),
                Some(short.levels()),
                None,
                None,
            ) else {
                return (None, None);
            };
            if reverse {
                return (b, Some(a));
            }
            return (Some(a), b);
        }
        (
            self.pyramid(
                device,
                encoder,
                source,
                size,
                glow,
                (leases, None),
                None,
                lighting
                    .filter(|_| flare.is_none_or(|f| f == glow))
                    .map(|v| (v, retained)),
                deferred,
            )
            .map(|pair| pair.0),
            None,
        )
    }

    fn share(&self, size: [u32; 2], a: HighlightSettings, b: HighlightSettings) -> bool {
        #[cfg(test)]
        if let Some(force) = self.force_shared {
            return force;
        }
        crate::specialization::Family::new(
            "Bloom + flare",
            1,
            ("shared prefix", true),
            ("separate", false),
        )
        .choose_frame(size, (a.mask, b.mask, a.quality, a.per_channel))
    }
}

pub(super) fn reconstruct(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    expand: &Filter,
    sampler: &wgpu::Sampler,
    scratch: &mut Vec<Scratch>,
    raw: &[Level],
) -> BloomOutput {
    let count = raw.len().saturating_sub(1).max(1);
    let mut allocations = 0;
    for level in &raw[scratch.len().min(count)..count] {
        let view = attachment_view(
            device,
            level.size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING,
            "XRack shared highlights",
        );
        let input = expand.bind(device, &view, sampler, None);
        scratch.push(Scratch { view, input });
        allocations += 1;
    }
    // Copy each retained blend destination exactly once. The deepest
    // level is read directly, and the HDR conversion occurs only once.
    for (level, out) in raw.iter().zip(&scratch[..count]) {
        let src = level.view.texture();
        encoder.copy_texture_to_texture(
            src.as_image_copy(),
            out.view.texture().as_image_copy(),
            src.size(),
        );
    }
    let mut pixels = 0;
    for i in (1..raw.len()).rev() {
        let from = if i == raw.len() - 1 {
            &raw[i].expand_input
        } else {
            &scratch[i].input
        };
        crate::rdg::sample_images([if i == raw.len() - 1 {
            &raw[i].view
        } else {
            &scratch[i].view
        }]);
        expand.draw(encoder, &scratch[i - 1].view, from);
        pixels += raw[i - 1].size.into_iter().map(u64::from).product::<u64>();
    }
    BloomOutput {
        shared: true,
        view: scratch[0].view.clone(),
        passes: (raw.len() - 1) as u64,
        tile_savings: 0,
        pixels,
        allocations,
    }
}

#[test]
fn shared_highlight_eligibility_preserves_filter_parameters() {
    let a = HighlightSettings::new(1., 5);
    let b = HighlightSettings::new(1., 3);
    assert!(compatible(a, b) && compatible(b, a));
    assert!(!compatible(a, a));
    assert!(!compatible(a, b.with_gain(1.5)));
    assert!(!compatible(a, HighlightSettings::new(0.8, 3)));
    assert!(!compatible(a, HighlightSettings { mask: 5, ..b }));
    assert!(!compatible(a, HighlightSettings { quality: true, ..b }));
    assert!(!compatible(a, HighlightSettings::color_bias(1., 1., 3)));
}
