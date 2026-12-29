//! Per-entry shader resource effects. The caller assigns resource versions
//! and attachments, while Naga supplies the transitive binding access set.
use super::*;
#[cfg(test)]
mod tests;
use wgpu::naga::{self as n, valid::GlobalUse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingKind {
    Buffer,
    Texture { depth: bool, multisampled: bool },
    Sampler,
}
#[derive(Debug, Clone)]
pub struct ShaderBinding {
    pub group: u32,
    pub binding: u32,
    pub name: String,
    pub kind: BindingKind,
    /// Samplers have no mutable payload or transition.
    pub access: Option<Access>,
    /// Minimum protocol payload, including one element for a runtime array.
    pub minimum_bytes: u64,
}
#[derive(Debug, Clone)]
pub struct ShaderEntry {
    pub stage: n::ShaderStage,
    pub bindings: Vec<ShaderBinding>,
    pub colors: usize,
    pub workgroup_size: [u32; 3],
}
#[derive(Debug, Clone)]
pub struct ShaderInterface(BTreeMap<String, ShaderEntry>);

fn storage(flags: GlobalUse) -> Access {
    if flags.contains(GlobalUse::ATOMIC) || flags.contains(GlobalUse::WRITE | GlobalUse::READ) {
        Access::StorageReadWrite
    } else if flags.contains(GlobalUse::WRITE) {
        Access::StorageWrite
    } else {
        Access::StorageRead
    }
}
impl ShaderInterface {
    pub fn wgsl(source: &str) -> Result<Self, String> {
        let module = n::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
        Self::reflect(&module)
    }
    pub fn reflect(module: &n::Module) -> Result<Self, String> {
        use n::{AddressSpace as A, ImageClass as I, TypeInner as T};
        let info = n::valid::Validator::new(
            n::valid::ValidationFlags::all(),
            n::valid::Capabilities::all(),
        )
        .validate(module)
        .map_err(|e| e.to_string())?;
        let mut layouts = n::proc::Layouter::default();
        layouts.update(module.to_ctx()).map_err(|e| e.to_string())?;
        let mut entries = BTreeMap::new();
        for (i, ep) in module.entry_points.iter().enumerate() {
            let mut bindings = Vec::new();
            for (id, var) in module.global_variables.iter() {
                let Some(at) = var.binding.as_ref() else {
                    continue;
                };
                let flags = info.get_entry_point(i)[id];
                if flags.is_empty() {
                    continue;
                }
                let (kind, access) = match (var.space, &module.types[var.ty].inner) {
                    (A::Uniform, _) => (BindingKind::Buffer, Some(Access::Uniform)),
                    (A::Storage { .. }, _) => (BindingKind::Buffer, Some(storage(flags))),
                    (A::Handle, T::Sampler { .. }) => (BindingKind::Sampler, None),
                    (A::Handle, T::Image { class, .. }) => {
                        let (depth, multisampled, access) = match *class {
                            I::Sampled { multi, .. } => (false, multi, Access::Sample),
                            I::Depth { multi } => (true, multi, Access::Sample),
                            I::Storage { .. } => (false, false, storage(flags)),
                            _ => return Err(format!("unsupported texture in {}", ep.name)),
                        };
                        (
                            BindingKind::Texture {
                                depth,
                                multisampled,
                            },
                            Some(access),
                        )
                    }
                    _ => {
                        return Err(format!(
                            "unsupported binding {}:{} in {}",
                            at.group, at.binding, ep.name
                        ));
                    }
                };
                bindings.push(ShaderBinding {
                    minimum_bytes: if kind == BindingKind::Buffer {
                        u64::from(layouts[var.ty].size)
                    } else {
                        0
                    },
                    group: at.group,
                    binding: at.binding,
                    name: var.name.clone().unwrap_or_default(),
                    kind,
                    access,
                });
            }
            bindings.sort_unstable_by_key(|v| (v.group, v.binding));
            let mut colors = 0usize;
            if ep.stage == n::ShaderStage::Fragment
                && let Some(out) = &ep.function.result
            {
                let mut locations = Vec::new();
                let mut collect = |b: &Option<n::Binding>| {
                    if let Some(n::Binding::Location { location, .. }) = b {
                        locations.push(*location as usize);
                    }
                };
                if let T::Struct { members, .. } = &module.types[out.ty].inner {
                    for m in members {
                        collect(&m.binding);
                    }
                } else {
                    collect(&out.binding);
                }
                locations.sort_unstable();
                if locations.iter().copied().ne(0..locations.len()) {
                    return Err("sparse or duplicate output locations".into());
                }
                colors = locations.len();
            }
            if entries
                .insert(
                    ep.name.clone(),
                    ShaderEntry {
                        workgroup_size: ep.workgroup_size,
                        stage: ep.stage,
                        bindings,
                        colors,
                    },
                )
                .is_some()
            {
                return Err("ambiguous entry name".into());
            }
        }
        Ok(Self(entries))
    }
    pub fn entry(&self, name: &str) -> Result<&ShaderEntry, String> {
        self.0
            .get(name)
            .ok_or_else(|| format!("missing shader entry {name}"))
    }
}

impl FrameGraph {
    /// Declare one compute entry or a fullscreen fragment entry with a
    /// resource-free vertex stage. Bindings map to whole immutable versions.
    /// A true attachment flag means its previous contents must be loaded.
    pub fn reflected(
        &mut self,
        label: impl Into<String>,
        entry: &ShaderEntry,
        mut bind: impl FnMut(&ShaderBinding) -> Option<Resource>,
        colors: &[(Resource, bool)],
        keep: bool,
    ) -> Result<usize, String> {
        self.reflected_ranges(
            label,
            entry,
            |b| bind(b).map(|r| (r, 0..u64::MAX)),
            colors,
            keep,
        )
    }

    /// Narrow a reflected binding to the bytes or subresources touched by
    /// this entry. The shader still determines the access mode. The caller
    /// must cover every address the entry can reach on the submitted grid.
    pub fn reflected_ranges(
        &mut self,
        label: impl Into<String>,
        entry: &ShaderEntry,
        mut bind: impl FnMut(&ShaderBinding) -> Option<(Resource, Range<u64>)>,
        colors: &[(Resource, bool)],
        keep: bool,
    ) -> Result<usize, String> {
        let pipe = match entry.stage {
            n::ShaderStage::Fragment => Pipe::Graphics,
            n::ShaderStage::Compute => Pipe::Compute,
            _ => return Err("expected a fragment or compute entry".into()),
        };
        if entry.colors != colors.len() {
            return Err("attachment count disagrees with shader".into());
        }
        let mut uses = Vec::new();
        for b in &entry.bindings {
            let Some(access) = b.access else {
                continue;
            };
            let (id, range) = bind(b)
                .ok_or_else(|| format!("missing binding {}:{} ({})", b.group, b.binding, b.name))?;
            let desc = self
                .resources
                .get(id.0)
                .filter(|r| r.id == id)
                .ok_or("foreign shader resource")?;
            let ok = match (desc.kind, b.kind) {
                (Kind::Buffer { bytes }, BindingKind::Buffer) => bytes >= b.minimum_bytes,
                (
                    Kind::Image { format, .. },
                    BindingKind::Texture {
                        depth,
                        multisampled: false,
                    },
                ) => depth == format.is_depth_stencil_format(),
                (
                    Kind::Attachment {
                        format, samples, ..
                    },
                    BindingKind::Texture {
                        depth,
                        multisampled,
                    },
                ) => depth == format.is_depth_stencil_format() && (samples > 1) == multisampled,
                _ => false,
            };
            if !ok {
                return Err(format!("incompatible shader resource {}", desc.name));
            }
            uses.push(id.at(range, access));
        }
        for &(id, load) in colors {
            uses.push(id.all(if load {
                Access::ColorLoad
            } else {
                Access::Color
            }));
        }
        Ok(self.pass(label, pipe, uses, keep))
    }
}

#[test]
fn reflection_recovers_helper_reads_and_checks_loads() -> Result<(), String> {
    let interface = ShaderInterface::wgsl(
        r#"
    @group(0) @binding(0) var<storage,read> src:array<u32>;
    @group(0) @binding(1) var<storage,read_write> out:array<u32>;
    @group(1) @binding(3) var<storage,read> unused:array<u32>;
    fn load_value()->u32{return src[0];}
    @compute @workgroup_size(1) fn create(){out[0]=load_value();}
    @compute @workgroup_size(1) fn update(){out[0]+=1u;}
    "#,
    )?;
    let mut g = FrameGraph::default();
    let a = g.resource("source", Kind::Buffer { bytes: 4 }, true);
    let b = g.resource("output", Kind::Buffer { bytes: 4 }, false);
    let create = interface.entry("create")?;
    assert_eq!(create.bindings.len(), 2);
    assert!(
        g.reflected("missing", create, |_| None, &[], false)
            .is_err()
    );
    let mut bad = g.clone();
    bad.reflected("update", interface.entry("update")?, |_| Some(b), &[], true)?;
    assert!(bad.compile(false).is_err());
    let write = g.reflected(
        "write",
        create,
        |v| Some(if v.binding == 0 { a } else { b }),
        &[],
        false,
    )?;
    g.reflected("update", interface.entry("update")?, |_| Some(b), &[], true)?;
    let p = g.compile(false)?;
    assert_eq!(p.passes[1].dependencies, vec![write]);
    assert_eq!(p.passes[1].barriers[0].to, Access::StorageReadWrite);
    Ok(())
}
