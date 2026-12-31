//! Typed graph programs. The declaration and the executable bind groups
//! use the same reflected WGSL entry points. Resource IDs live only in
//! Task::uses so linked subgraphs preserve exactly the same program.
use super::*;
mod coverage;
mod encode;
mod initialize;
pub(super) use initialize::{clear_prefix, clear_usage, initial_writes};
mod layout;
pub(super) use layout::view as shader_view;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(in crate::rdg) mod native;
#[cfg(all(
    test,
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod native_tests;
mod raster;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
pub(super) use encode::Programs;
use layout::Binding;
pub use raster::{ColorOutput, DepthOutput, DrawWork, IndexStream, Raster, VertexStream};
use std::sync::Arc;
use wgpu::naga as n;

/// Explicit subresources narrow the actual GPU binding as well as the
/// dependency. Buffer ranges use bytes and image ranges use layer*mips+mip.
#[derive(Debug, Clone)]
pub enum ShaderInput {
    Resource(Resource),
    Range(Resource, Range<u64>),
    Plane(ImagePlane),
    /// A rectangular subview. Both ranges are half-open. Only the selected
    /// mip intervals participate in hazards and private queue copies.
    ImageView {
        image: Resource,
        mips: Range<u32>,
        layers: Range<u32>,
    },
    /// Store the sampler state so the same filtering can be bound on either queue.
    Sampler(wgpu::SamplerDescriptor<'static>),
}
/// (group, binding, value). The order of these triples is immaterial.
pub type ShaderArgument = (u32, u32, ShaderInput);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grid {
    Direct([u32; 3]),
    Indirect { buffer: Resource, offset: u64 },
}

#[derive(Clone, Debug, Hash)]
enum DispatchCount {
    Direct([u32; 3]),
    Indirect(usize),
}
#[derive(Clone, Debug, Hash)]
enum KindOfProgram {
    Dispatch {
        entry: Arc<str>,
        count: DispatchCount,
    },
    Render(Box<raster::Pass>),
}
#[derive(Clone, Debug, Hash)]
pub(super) struct Shader {
    pub(in crate::rdg) full_store: Option<usize>,
    // Only set for the closed set of engine-owned scene programs.
    // An application-provided shader always uses the public wgpu path.
    pub(in crate::rdg) builtin: bool,
    source: Arc<str>,
    bindings: Vec<Binding>,
    op: KindOfProgram,
}
impl FrameGraph {
    fn append_program(
        &mut self,
        name: String,
        uses: Vec<Use>,
        shader: Shader,
        keep: bool,
    ) -> usize {
        let pipe = match shader.op {
            KindOfProgram::Dispatch { .. } => Pipe::Compute,
            KindOfProgram::Render(_) => Pipe::Graphics,
        };
        let pass = self.pass(name, pipe, uses, keep);
        self.tasks[pass].async_eligible = false;
        self.tasks[pass].program = Some(Program::Shader(Arc::new(shader)));
        pass
    }
    fn indirect_args(&self, id: Resource, offset: u64, bytes: u64) -> Result<Use, String> {
        let Kind::Buffer { bytes: limit } = self.binding_kind(id)? else {
            return Err("expected an indirect buffer".into());
        };
        let end = offset
            .checked_add(bytes)
            .filter(|end| *end <= limit)
            .ok_or("indirect arguments outside buffer")?;
        if !offset.is_multiple_of(4) {
            return Err("unaligned indirect arguments".into());
        }
        Ok(id.at(offset..end, Access::Indirect))
    }

    /// All reachable bindings are required. Kernels with private
    /// outputs and representable resource views can enter the native scheduler.
    /// Other dispatches use a primary compute pass.
    pub fn dispatch_shader(
        &mut self,
        name: impl Into<String>,
        source: &str,
        entry: &str,
        inputs: &[ShaderArgument],
        grid: Grid,
    ) -> Result<usize, String> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err("empty compute label".into());
        }
        let module = n::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
        let interface = ShaderInterface::reflect(&module)?;
        let stage = interface.entry(entry)?;
        if stage.stage != n::ShaderStage::Compute || !module.overrides.is_empty() {
            return Err("expected a concrete compute entry".into());
        }
        let (mut uses, bindings) = layout::reflect(self, &module, &[stage], inputs)?;
        if !uses.iter().any(|u| u.access.writes()) {
            return Err("managed dispatch needs a declared output".into());
        }
        let count = match grid {
            Grid::Direct(groups) => {
                if groups.contains(&0) {
                    return Err("empty compute grid".into());
                }
                if entry == "main"
                    && module.entry_points.len() == 1
                    && module.global_variables.len() == bindings.len()
                    && stages_for_private_queue(self, &module, &bindings, &uses)
                {
                    let pass = self.pass(name, Pipe::Compute, uses, false);
                    self.tasks[pass].program = Some(Program::Compute {
                        wgsl: source.into(),
                        groups,
                        #[cfg(xrg_live)]
                        filter: None,
                    });
                    return Ok(pass);
                }
                DispatchCount::Direct(groups)
            }
            Grid::Indirect { buffer, offset } => {
                let index = uses.len();
                uses.push(self.indirect_args(buffer, offset, 12)?);
                DispatchCount::Indirect(index)
            }
        };
        let shader = Shader {
            builtin: false,
            full_store: coverage::full_store(self, &module, entry, grid, &bindings, &uses),
            source: source.into(),
            bindings,
            op: KindOfProgram::Dispatch {
                entry: entry.into(),
                count,
            },
        };
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let eligible = shader.eligible(self, &uses, &module);
        let pass = self.append_program(name, uses, shader, false);
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.tasks[pass].async_eligible = eligible;
        }
        Ok(pass)
    }
}

fn stages_for_private_queue(
    g: &FrameGraph,
    module: &n::Module,
    bindings: &[Binding],
    uses: &[Use],
) -> bool {
    bindings.len()==uses.len()&&!uses.is_empty()&&
        bindings.iter().zip(uses).enumerate().all(|(i,(b,u))|{
            let desc=&g.resources[u.resource.0];
            b.group==0&&b.binding as usize==i&&matches!(b.location,layout::Location::Buffer(_))
            && !desc.sized_binding&&u.range==(0..desc.kind.units())
            && if i==0{!desc.imported&&matches!(u.access,Access::StorageWrite|Access::StorageReadWrite)}
               else{u.resource!=uses[0].resource && u.access==Access::StorageRead}
        })&&module.global_variables.iter().all(|(_,v)|{
            matches!(v.space,n::AddressSpace::Storage{access} if
                access.contains(n::StorageAccess::STORE)==v.binding.as_ref().is_some_and(|b|b.binding==0))
        })
}
