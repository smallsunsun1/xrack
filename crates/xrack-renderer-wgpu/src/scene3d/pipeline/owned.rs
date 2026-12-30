use super::MaterialProgram;
use std::sync::Arc;
use xrack_runtime::scene_effect::ShaderTextureKinds;

// Material program references belong to the draw stack. Retain only their
// immutable shader source, texture interface and device-local layout.
#[derive(Clone, PartialEq)]
pub(in crate::scene3d) struct OwnedProgram {
    source: Arc<str>,
    slots: usize,
    kinds: ShaderTextureKinds,
    layout: Option<wgpu::BindGroupLayout>,
}

impl OwnedProgram {
    pub(in crate::scene3d) fn new(p: MaterialProgram<'_>) -> Self {
        Self {
            source: p.source.clone(),
            slots: p.slots,
            kinds: p.kinds,
            layout: p.layout.cloned(),
        }
    }
    pub(in crate::scene3d) fn program(&self) -> MaterialProgram<'_> {
        MaterialProgram {
            source: &self.source,
            slots: self.slots,
            kinds: self.kinds,
            layout: self.layout.as_ref(),
        }
    }
}
