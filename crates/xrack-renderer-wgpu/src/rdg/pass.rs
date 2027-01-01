//! Internal pass identity for late command binding. A graph-local draw
//! carries its declaration index. Labels and shader entry strings are for
//! diagnostics and pipeline lookup only.
use super::FrameGraph;
use xrack_runtime::scene3d::forward_view::Pass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PassId(usize);
impl PassId {
    pub(super) fn at(index: usize) -> Self {
        Self(index)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassKind {
    Custom,
    View(Pass),
    Screen(PassId),
    Resident,
    ClearTriangleMasks,
    ClearClusterMasks,
    CopyClusterMasks,
    BloomExtract,
    BloomReduce,
    BloomExpand,
    DisplayTransform,
}

impl PassKind {
    pub(crate) fn is_filter(self) -> bool {
        matches!(
            self,
            Self::BloomExtract | Self::BloomReduce | Self::BloomExpand
        )
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::View(pass) => match pass {
                Pass::Shadow => "Shadow",
                Pass::Depth => "Depth",
                Pass::Evaluate => "Evaluate",
                Pass::Soften => "Soften",
                Pass::Clusters => "Clusters",
                Pass::World => "World",
                Pass::Classify => "Classify",
                Pass::Prefix => "Prefix",
                Pass::Emit => "Emit",
                Pass::Forward => "Forward",
                Pass::TraceIndirect => "TraceIndirect",
                Pass::DenoiseIndirect => "DenoiseIndirect",
                Pass::BounceIndirect => "BounceIndirect",
                Pass::CompositeIndirect => "CompositeIndirect",
                Pass::Resolve => "Resolve",
            },
            Self::Screen(_) => "screen",
            Self::Resident => "GpuWorld",
            Self::ClearTriangleMasks => "clear triangle masks",
            Self::ClearClusterMasks => "clear cluster masks",
            Self::CopyClusterMasks => "copy cluster masks",
            Self::BloomExtract => "Bloom extract",
            Self::BloomReduce => "Bloom reduce",
            Self::BloomExpand => "Bloom expand",
            Self::DisplayTransform => "display transform",
        }
    }
}

impl FrameGraph {
    pub(crate) fn screen_pass(&mut self, index: usize) -> PassId {
        let id = PassId(index);
        self.tasks[index].kind = PassKind::Screen(id);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rdg::Pipe;

    #[test]
    fn matching_labels_do_not_grant_builtin_identity() {
        let mut g = FrameGraph::default();
        let custom = g.pass("Forward", Pipe::Graphics, [], true);
        let view = g.builtin(PassKind::View(Pass::Forward), Pipe::Graphics, [], true);
        assert_eq!(g.tasks[custom].kind, PassKind::Custom);
        assert_ne!(g.tasks[custom].kind, g.tasks[view].kind);
        g.tasks[view].name = "renamed".to_owned();
        assert_eq!(g.tasks[view].kind, PassKind::View(Pass::Forward));
        let a = g.pass("screen", Pipe::Graphics, [], true);
        let b = g.pass("screen", Pipe::Graphics, [], true);
        assert_ne!(g.screen_pass(a), g.screen_pass(b));
    }
}
