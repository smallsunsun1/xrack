//! The serial and native paths share the reflected bindings. Compact the
//! selected entry and remap its descriptor positions, never the shader math.
use super::*;
use layout::Location;
use wgpu::naga as n;

impl Shader {
    pub(in crate::rdg) fn kernel(&self, uses: &[Use]) -> Option<(&str, Grid)> {
        let KindOfProgram::Dispatch { count, .. } = &self.op else {
            return None;
        };
        let grid = match count {
            DispatchCount::Direct(grid) => Grid::Direct(*grid),
            DispatchCount::Indirect(i) => {
                let u = uses.get(*i)?;
                Grid::Indirect {
                    buffer: u.resource,
                    offset: u.range.start,
                }
            }
        };
        Some((&self.source, grid))
    }

    pub(super) fn eligible(&self, graph: &FrameGraph, uses: &[Use], module: &n::Module) -> bool {
        let Some((_, grid)) = self.kernel(uses) else {
            return false;
        };
        if !uses.iter().any(|u| u.access.writes()) {
            return false;
        }
        let mut seen = BTreeSet::new();
        if let Grid::Indirect { buffer, .. } = grid {
            if graph.resources[buffer.0].sized_binding {
                return false;
            }
            seen.insert(buffer);
        }
        for binding in &self.bindings {
            let Some((_, var)) = module.global_variables.iter().find(|(_, v)| {
                v.binding
                    == Some(n::ResourceBinding {
                        group: binding.group,
                        binding: binding.binding,
                    })
            }) else {
                return false;
            };
            let i = match &binding.location {
                Location::Buffer(i) | Location::Texture(i, wgpu::TextureViewDimension::D2) => *i,
                Location::Sampler(s)
                    if s.portable()
                        && matches!(
                            module.types[var.ty].inner,
                            n::TypeInner::Sampler { comparison: false }
                        ) =>
                {
                    continue;
                }
                _ => return false,
            };
            let u = &uses[i];
            let r = &graph.resources[u.resource.0];
            if r.sized_binding
                || !seen.insert(r.id)
                || (r.imported && u.access.writes())
                || overlap::schedule::Slice::new(r.kind, u).is_none()
            {
                return false;
            }
            let ok = match r.kind {
                Kind::Buffer { bytes } if bytes.is_multiple_of(4) && bytes >= 4 => {
                    match var.space {
                        n::AddressSpace::Storage { access } => {
                            access.contains(n::StorageAccess::STORE) == u.access.writes()
                        }
                        n::AddressSpace::Uniform => u.access == Access::Uniform,
                        _ => false,
                    }
                }
                Kind::Image { format, .. }
                | Kind::Attachment {
                    format, samples: 1, ..
                } if !format.is_depth_stencil_format() && heap::formats::supported(format) => {
                    match module.types[var.ty].inner {
                        n::TypeInner::Image {
                            class: n::ImageClass::Storage { access, .. },
                            ..
                        } => access == n::StorageAccess::STORE && u.access == Access::StorageWrite,
                        n::TypeInner::Image {
                            class: n::ImageClass::Sampled { multi: false, .. },
                            ..
                        } => u.access == Access::Sample,
                        _ => false,
                    }
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        seen.len() == uses.len()
    }
}

impl Physical {
    pub(in crate::rdg) fn buffer(&self) -> Result<&wgpu::Buffer, String> {
        match self {
            Self::Buffer(b) => Ok(b),
            _ => Err("expected a private buffer".into()),
        }
    }
}
/// Indirect arguments are a validated, immutable 12-byte snapshot.
pub(in crate::rdg) enum NativeGrid {
    Direct([u32; 3]),
    Indirect(wgpu::Buffer),
}
pub(in crate::rdg) enum View {
    Buffer(wgpu::Buffer, Access),
    Image(
        wgpu::Texture,
        wgpu::TextureView,
        Access,
        overlap::image::States,
    ),
    Sampler(wgpu::SamplerDescriptor<'static>),
}
pub(in crate::rdg) struct Native {
    pub code: Arc<compute::ComputeCode>,
    pub views: Vec<View>,
}
impl Native {
    pub(in crate::rdg) fn bind(
        task: &Task,
        storage: &BTreeMap<Resource, Physical>,
        states: Option<&BTreeMap<Resource, overlap::image::States>>,
        lane: &ComputeLane,
    ) -> Result<Self, String> {
        let Some(Program::Shader(s)) = &task.program else {
            return Err("missing managed program".into());
        };
        let KindOfProgram::Dispatch { entry, count } = &s.op else {
            return Err("expected compute program".into());
        };
        let limits = lane.device.limits();
        let mut remap = BTreeMap::new();
        let mut views = Vec::new();
        let mut bindings = s.bindings.iter().collect::<Vec<_>>();
        // Writable descriptors first, followed by shader resources,
        // uniforms and samplers in their original, stable slot order.
        bindings.sort_by_key(|b| match &b.location {
            Location::Sampler(_) => 3,
            Location::Buffer(i) | Location::Texture(i, _) => match task.uses[*i].access {
                a if a.writes() => 0,
                Access::Uniform => 2,
                _ => 1,
            },
        });
        for b in bindings {
            let view = match &b.location {
                Location::Buffer(i) | Location::Texture(i, _) => {
                    let u = &task.uses[*i];
                    match storage.get(&u.resource).ok_or("missing private resource")? {
                        Physical::Buffer(buf) => {
                            let cap = if u.access == Access::Uniform {
                                limits.max_uniform_buffer_binding_size
                            } else {
                                limits.max_storage_buffer_binding_size
                            };
                            if buf.size() > cap {
                                return Err("oversized native binding".into());
                            }
                            View::Buffer(buf.clone(), u.access)
                        }
                        Physical::Texture(img) => View::Image(
                            img.clone(),
                            img.create_view(&Default::default()),
                            u.access,
                            states
                                .and_then(|m| m.get(&u.resource))
                                .ok_or("missing private texture state")?
                                .clone(),
                        ),
                    }
                }
                Location::Sampler(sampler) => View::Sampler(sampler.0.clone()),
            };
            remap.insert((b.group, b.binding), views.len() as u32);
            views.push(view);
        }
        let code = lane.code(&s.source, Some((entry, remap)))?;
        let [program] = code.module.entry_points.as_slice() else {
            return Err("missing native entry".into());
        };
        let [x, y, z] = program.workgroup_size;
        if x > limits.max_compute_workgroup_size_x
            || y > limits.max_compute_workgroup_size_y
            || z > limits.max_compute_workgroup_size_z
            || x.saturating_mul(y).saturating_mul(z) > limits.max_compute_invocations_per_workgroup
            || matches!(count,DispatchCount::Direct(grid) if grid.iter().any(|&v|v==0||v>limits.max_compute_workgroups_per_dimension))
            || s.bindings.len() > limits.max_bindings_per_bind_group as usize
        {
            return Err("native dispatch exceeds device limits".into());
        }
        Ok(Self { code, views })
    }
}
impl View {
    pub(in crate::rdg) fn output_buffer(views: &[Self]) -> Result<&wgpu::Buffer, String> {
        match views.first() {
            Some(Self::Buffer(b, access)) if access.writes() => Ok(b),
            _ => Err("expected a private buffer output".into()),
        }
    }
}
