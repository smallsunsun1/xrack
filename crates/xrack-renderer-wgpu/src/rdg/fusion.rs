//! Fuse guarded, same-pixel fragment functions from one validated WGSL library.
//! The common graph canonicalizes transitive arguments. Only pure helper
//! calls can move ahead of the guards; final shading stays inside each guard.
use super::{CommonGraph, ShaderInterface, ValueId};
use std::collections::{BTreeMap, BTreeSet};
use wgpu::naga as n;

pub struct FragmentGraph {
    graph: CommonGraph<String, ()>,
    position: ValueId,
    uv: Option<ValueId>,
    calls: BTreeMap<ValueId, (String, Vec<ValueId>)>,
    outputs: Vec<(ValueId, ValueId)>,
}
pub struct FusedFragment {
    pub source: String,
    pub interface: ShaderInterface,
    pub eliminated: usize,
    pub targets: usize,
    pub used_mlir: bool,
    pub cost: super::FusionCost,
}
impl Default for FragmentGraph {
    fn default() -> Self {
        let mut graph = CommonGraph::default();
        let position = graph.import(());
        Self {
            graph,
            position,
            uv: None,
            calls: BTreeMap::new(),
            outputs: Vec::new(),
        }
    }
}
fn identifier(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
impl FragmentGraph {
    pub fn position(&self) -> ValueId {
        self.position
    }
    /// A perspective-correct location 0 varying supplied by the fullscreen vertex shader.
    pub fn uv(&mut self) -> ValueId {
        *self.uv.get_or_insert_with(|| self.graph.import(()))
    }
    /// The caller certifies matching sample coordinates, immutable inputs,
    /// attachment precision, and that the helper is safe to evaluate eagerly.
    pub fn call(&mut self, helper: &str, inputs: &[ValueId]) -> Result<ValueId, String> {
        if !identifier(helper) {
            return Err("invalid WGSL helper name".into());
        }
        let id = self.graph.pure(helper.to_owned(), (), inputs)?;
        self.calls.insert(id, (helper.to_owned(), inputs.to_vec()));
        Ok(id)
    }
    /// Guard must return bool. The shading helper returns a vec4f or
    /// a named structure of vec4f fields. A false guard produces zero in its target group.
    pub fn output(&mut self, guard: ValueId, shade: ValueId) -> Result<(), String> {
        if !self.calls.contains_key(&guard) || !self.calls.contains_key(&shade) {
            return Err("missing fragment producer".into());
        }
        self.outputs.push((guard, shade));
        Ok(())
    }

    /// Link a pure texture filter across two input images and two outputs.
    /// The entry points share the vertex UV, sampling convention and library.
    /// Reuse this on an existing fused module to append other filter pairs.
    pub fn pair_filter(
        library: &str,
        entry: &str,
        filter: &str,
        images: [&str; 2],
    ) -> Result<FusedFragment, String> {
        if !identifier(filter) || !identifier(entry) || images.iter().any(|s| !identifier(s)) {
            return Err("invalid filter identifier".into());
        }
        use std::fmt::Write;
        let mut source = library.to_string();
        let mut graph = Self::default();
        let uv = graph.uv();
        let predicate = format!("enabled_{entry}");
        writeln!(source, "\nfn {predicate}()->bool{{return true;}}").map_err(|e| e.to_string())?;
        let enabled = graph.call(&predicate, &[])?;
        for (i, texture) in images.iter().enumerate() {
            let helper = format!("apply_{entry}_{i}");
            writeln!(
                source,
                "fn {helper}(v:vec2f)->vec4f{{return {filter}({texture},v);}}"
            )
            .map_err(|e| e.to_string())?;
            let value = graph.call(&helper, &[uv])?;
            graph.output(enabled, value)?;
        }
        graph.compile(&source, entry, 2)
    }

    #[cfg(xrg_live)]
    pub(crate) fn bake(&self) -> Result<super::common::Frozen, String> {
        let roots: Vec<_> = self.outputs.iter().flat_map(|&(g, s)| [g, s]).collect();
        self.graph.bake(&roots)
    }

    pub fn compile(
        &self,
        library: &str,
        entry: &str,
        max_targets: usize,
    ) -> Result<FusedFragment, String> {
        use n::{
            TypeInner,
            valid::{Capabilities, GlobalUse, ValidationFlags, Validator},
        };
        use std::fmt::Write;
        if !identifier(entry) || self.outputs.is_empty() || self.outputs.len() > max_targets {
            return Err("invalid fragment entry or target budget".into());
        }
        let module = n::front::wgsl::parse_str(library).map_err(|e| e.emit_to_string(library))?;
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|e| e.to_string())?;
        let roots: Vec<_> = self.outputs.iter().flat_map(|&(g, s)| [g, s]).collect();
        let plan = self.graph.compile(&roots)?;
        let owner = |id| {
            plan.producer(id)
                .ok_or_else(|| "missing live expression".to_string())
        };
        let mut outputs = BTreeMap::new();
        let mut fields = String::new();
        let mut result = Vec::new();
        let mut guards = Vec::new();
        let mut predicates = BTreeSet::new();
        for (i, &(guard, shade)) in self.outputs.iter().enumerate() {
            let guard = owner(guard)?;
            let shade = owner(shade)?;
            let name = &self.calls[&shade].0;
            let (_, function) = module
                .functions
                .iter()
                .find(|(_, f)| f.name.as_ref() == Some(name))
                .ok_or("missing shader function")?;
            let ty = &module.types[function.result.as_ref().ok_or("missing result")?.ty];
            let color = TypeInner::Vector {
                size: n::VectorSize::Quad,
                scalar: n::Scalar::F32,
            };
            let mut targets = Vec::new();
            let mut emit = |field: &str| -> Result<(), String> {
                let k = result.len();
                if k >= max_targets {
                    return Err("insufficient color targets".into());
                }
                writeln!(fields, "@location({k}) color{k}: vec4f,").map_err(|e| e.to_string())?;
                let output = format!("out{k}");
                targets.push((output.clone(), field.to_owned()));
                result.push(output);
                Ok(())
            };
            if ty.inner == color {
                emit("")?;
            } else if let TypeInner::Struct { members, .. } = &ty.inner {
                ty.name.as_ref().ok_or("unnamed output")?;
                for member in members {
                    if module.types[member.ty].inner != color {
                        return Err("expected vec4f outputs".into());
                    }
                    emit(&format!(
                        ".{}",
                        member.name.as_ref().ok_or("anonymous field")?
                    ))?;
                }
            } else {
                return Err("expected vec4f or a named return structure".into());
            }
            if outputs.insert(shade, (i, guard, targets)).is_some() {
                return Err("duplicate terminal expression".into());
            }
            guards.push(guard);
        }
        let mut stack = guards.clone();
        while let Some(id) = stack.pop() {
            if predicates.insert(id) && id != self.position && Some(id) != self.uv {
                for &arg in &self.calls[&id].1 {
                    stack.push(owner(arg)?);
                }
            }
        }
        let mut names = BTreeMap::from([(self.position, "position".to_string())]);
        let varying = if let Some(id) = self.uv.filter(|&id| plan.producer(id).is_some()) {
            names.insert(id, "uv".to_owned());
            ", @location(0) uv: vec2f"
        } else {
            ""
        };
        let mut early = String::new();
        let mut body = String::new();
        let mut branches = Vec::new();
        // Terminal calls can have an independent guard and do not share
        // a data dependency with one another.
        for (index, &id) in plan.order().iter().enumerate() {
            let (helper, args) = &self.calls[&id];
            let (handle, function) = module
                .functions
                .iter()
                .find(|(_, f)| f.name.as_ref() == Some(helper))
                .ok_or_else(|| format!("unknown helper {helper}"))?;
            let facts = &info[handle];
            if function.arguments.len() != args.len()
                || facts.may_kill
                || !facts.uniformity.requirements.is_empty()
                || module.global_variables.iter().any(|(v, global)| {
                    let access = facts[v];
                    access.intersects(GlobalUse::WRITE | GlobalUse::ATOMIC)
                        || (!access.is_empty()
                            && matches!(
                                global.space,
                                n::AddressSpace::WorkGroup | n::AddressSpace::Private
                            ))
                })
            {
                return Err(format!("unsafe or incompatible helper {helper}"));
            }
            let mut params = Vec::new();
            for &input in args {
                params.push(
                    names
                        .get(&owner(input)?)
                        .ok_or("unavailable operand")?
                        .clone(),
                );
            }
            let call = format!("{helper}({})", params.join(","));
            if let Some((i, guard, targets)) = outputs.get(&id) {
                if predicates.contains(&id) {
                    return Err("shading output cannot guard a pass".into());
                }
                for (target, _) in targets {
                    writeln!(early, "var {target}: vec4f;").map_err(|e| e.to_string())?;
                }
                branches.push((*i, *guard, call, targets));
            } else {
                let symbol = format!("v{index}");
                let section = if predicates.contains(&id) {
                    &mut early
                } else {
                    &mut body
                };
                writeln!(section, "let {symbol} = {call};").map_err(|e| e.to_string())?;
                names.insert(id, symbol);
            }
        }
        // A guarded MRT helper is evaluated once. Only its individual
        // colors need mutable storage across the branch.
        for (i, g, call, targets) in branches {
            writeln!(body, "if {} {{ let shade{i} = {call};", names[&g])
                .map_err(|e| e.to_string())?;
            for (target, field) in targets {
                writeln!(body, "{target} = shade{i}{field};").map_err(|e| e.to_string())?;
            }
            body.push_str("}\n");
        }
        let predicate = guards
            .iter()
            .map(|id| names[id].as_str())
            .collect::<Vec<_>>()
            .join(" || ");
        let source = format!(
            "{library}\nstruct XRackFused_{entry} {{\n{fields}}}\n@fragment fn {entry}(@builtin(position) position: vec4f{varying}) -> XRackFused_{entry} {{\n{early}if {predicate} {{\n{body}}}\nreturn XRackFused_{entry}({});\n}}",
            result.join(",")
        );
        let interface = ShaderInterface::wgsl(&source)?;
        let live = self
            .calls
            .keys()
            .filter(|&&id| plan.producer(id).is_some())
            .count();
        let cost = super::shader_cost::measure(
            &module,
            &plan,
            &self.calls,
            &predicates,
            &self.outputs,
            result.len(),
        )?;
        Ok(FusedFragment {
            cost,
            source,
            interface,
            targets: result.len(),
            eliminated: live - plan.order().len(),
            used_mlir: plan.used_mlir(),
        })
    }
}
#[test]
fn rdg_auto_mrt_reuses_inputs_and_rejects_effects() -> Result<(), String> {
    let library = r#"
    struct Color { value: vec4f }
    fn pixel(p:vec4f)->f32 {return p.x;}
    fn valid(x:f32)->bool{return x>0.;}
    fn a(x:f32)->Color{return Color(vec4f(x));}
    fn b(x:f32)->Color{return Color(vec4f(1.-x));}
    "#;
    let mut g = FragmentGraph::default();
    for name in ["a", "b"] {
        let x = g.call("pixel", &[g.position()])?;
        let guard = g.call("valid", &[x])?;
        let value = g.call(name, &[x])?;
        g.output(guard, value)?;
    }
    let fused = g.compile(library, "joined", 2)?;
    assert_eq!(fused.targets, 2);
    assert_eq!(fused.source.matches(": vec4f;").count(), 2);
    assert!(!fused.source.contains("var out0: Color"));
    assert_eq!(fused.source.matches("= a(").count(), 1);
    assert_eq!(fused.source.matches("= b(").count(), 1);
    if fused.used_mlir {
        assert_eq!(fused.eliminated, 2);
        assert_eq!(fused.source.matches("= pixel(").count(), 1);
    } else {
        assert_eq!(fused.eliminated, 0);
        assert_eq!(fused.source.matches("= pixel(").count(), 2);
    }
    #[cfg(xrg_live)]
    if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
        assert!(fused.used_mlir);
    }
    assert!(g.compile(library, "joined", 1).is_err());
    let impure = format!(
        "var<private> counter:f32;\n{}",
        library.replace("return p.x;", "counter+=p.x;return counter;")
    );
    assert!(g.compile(&impure, "joined", 2).is_err());
    Ok(())
}
