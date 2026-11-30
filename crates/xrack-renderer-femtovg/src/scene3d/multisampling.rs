//! Per-viewport sample counts shared by attachments and render pipelines.

use wgpu::{Features, TextureFormat, TextureFormatFeatureFlags as FormatFlags};
use xrack_runtime::Node;

use super::{
    COLOR_FORMAT, DEPTH_FORMAT, HDR_FORMAT, screen_lighting,
    transparency::{ACCUMULATION, REVEALAGE},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum SampleCount {
    #[default]
    Single = 1,
    X2 = 2,
    X4 = 4,
    X8 = 8,
}

impl SampleCount {
    pub fn requested(node: &Node) -> Self {
        match node.int("multisample-count") {
            Some(1) => Self::Single,
            Some(2) => Self::X2,
            Some(4) => Self::X4,
            Some(8) => Self::X8,
            _ if node.boolean("multisampling", false) => Self::X4,
            _ => Self::Single,
        }
    }

    pub fn get(self) -> u32 {
        self as u32
    }

    pub fn multisampled(self) -> bool {
        self != Self::Single
    }

    pub fn slot(self) -> usize {
        self.get().ilog2() as usize
    }

    pub fn default_pipeline(self) -> bool {
        matches!(self, Self::Single | Self::X4)
    }

    fn supported(self, formats: FormatFlags) -> Self {
        [Self::X8, Self::X4, Self::X2]
            .into_iter()
            .find(|&count| count <= self && formats.sample_count_supported(count.get()))
            .unwrap_or(Self::Single)
    }
}

pub(super) struct SampleSupport {
    color: FormatFlags,
    hdr: FormatFlags,
    depth: FormatFlags,
    weighted: FormatFlags,
    reflection: FormatFlags,
    indirect: FormatFlags,
}

impl Default for SampleSupport {
    fn default() -> Self {
        Self {
            color: FormatFlags::empty(),
            hdr: FormatFlags::empty(),
            depth: FormatFlags::empty(),
            weighted: FormatFlags::empty(),
            reflection: FormatFlags::empty(),
            indirect: FormatFlags::empty(),
        }
    }
}

impl SampleSupport {
    pub fn new(adapter: &wgpu::Adapter, features: Features) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let flags = |format: TextureFormat, resolve: bool| {
            let caps = if features.contains(Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
                adapter.get_texture_format_features(format)
            } else {
                format.guaranteed_format_features(features)
            };
            if caps.allowed_usages.contains(usage)
                && (!resolve || caps.flags.contains(FormatFlags::MULTISAMPLE_RESOLVE))
            {
                caps.flags
            } else {
                FormatFlags::empty()
            }
        };
        Self {
            color: flags(COLOR_FORMAT, true),
            hdr: flags(HDR_FORMAT, true),
            depth: flags(DEPTH_FORMAT, false),
            weighted: flags(ACCUMULATION, false) & flags(REVEALAGE, false),
            reflection: flags(screen_lighting::REFLECTION_METADATA_FORMAT, false),
            indirect: flags(screen_lighting::INDIRECT_METADATA_FORMAT, false),
        }
    }

    pub fn select(
        &self,
        requested: SampleCount,
        hdr: bool,
        weighted: bool,
        effects: screen_lighting::ScreenSettings,
    ) -> SampleCount {
        if !requested.multisampled() {
            return requested;
        }
        // Screen lighting resolves radiance and then composites deltas into HDR samples.
        let mut formats = self.depth
            & if hdr || effects.active() {
                self.hdr
            } else {
                self.color
            };
        if weighted {
            formats &= self.weighted;
        }
        if effects.indirect.is_some() {
            formats &= self.indirect;
        } else if effects.active() {
            formats &= self.reflection;
        }
        requested.supported(formats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_quality_uses_only_supported_counts_at_or_below_the_request() {
        let samples = FormatFlags::MULTISAMPLE_X4 | FormatFlags::MULTISAMPLE_X8;
        assert_eq!(SampleCount::X8.supported(samples), SampleCount::X8);
        assert_eq!(SampleCount::X4.supported(samples), SampleCount::X4);
        assert_eq!(SampleCount::X2.supported(samples), SampleCount::Single);
        assert_eq!(SampleCount::Single.supported(samples), SampleCount::Single);
        let supported = SampleSupport {
            color: samples,
            depth: samples,
            hdr: samples,
            weighted: FormatFlags::MULTISAMPLE_X4,
            ..Default::default()
        };
        assert_eq!(
            supported.select(SampleCount::X8, false, true, Default::default()),
            SampleCount::X4
        );
    }
}
