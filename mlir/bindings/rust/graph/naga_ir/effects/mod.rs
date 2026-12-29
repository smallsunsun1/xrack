//! Link independently parsed scene_effect functions into a single fragment
//! entry. Only XRS can remove a virtual image. Preserve the RGBA16Float store,
//! alpha convention and strength of every original stage.
use super::{
    Bin, Builder, E, Math, Module, Scalar, TypeInner, Val, builder::operands, ffi, helper, lower,
    tile::metal_half, ty, validate,
};
use crate::xrs_ops;
use naga::{
    Block, Function, FunctionResult, Handle, ShaderStage, Span, Statement as S, StructMember, Type,
    VectorSize::{Bi, Quad, Tri},
};

mod neighborhood;
mod sampling;
pub use neighborhood::{Neighborhood, NeighborhoodPath, TileLimit, compile_neighborhood};
use sampling::Samples;

type Ty = Handle<Type>;
type FnId = Handle<Function>;

pub struct PointEffect {
    module: Module,
    function: FnId,
    samples: Option<Samples>,
    full_strength: bool,
    cost: usize,
}
pub struct FusedEffects {
    pub module: Module,
    pub before: String,
    pub after: String,
}

fn vector(size: naga::VectorSize) -> TypeInner {
    TypeInner::Vector {
        size,
        scalar: Scalar::F32,
    }
}

impl PointEffect {
    /// Accept a complete, host-wrapped XRack color effect. Never infer locality
    /// from the shader text, a helper name alone, or an unproved UV identity.
    pub fn parse(source: &str) -> Result<Self, String> {
        Self::import(source, None)
    }
    /// The input grid and output grid must be identical. Bind exactly these
    /// XY parameters for every invocation of the resulting program.
    pub fn parse_neighborhood(source: &str, params: [f32; 2]) -> Result<Self, String> {
        Self::import(source, Some(params))
    }
    pub fn offsets(&self) -> &[[i32; 2]] {
        self.samples
            .as_ref()
            .map_or(&[[0, 0]], |s| s.offsets.as_slice())
    }
    /// Specialize only when the caller guarantees strength == 1 and includes
    /// that fact in its cache key. Neighboring consumers can then share the
    /// conversion from premultiplied to straight color.
    pub fn full_strength(mut self) -> Self {
        self.full_strength = true;
        self
    }
    pub fn cost(&self) -> usize {
        self.cost
    }
    fn import(source: &str, params: Option<[f32; 2]>) -> Result<Self, String> {
        let module = super::parse_wgsl(source)?;
        let function = helper(&module, "scene_effect")?;
        let f = &module.functions[function];
        if f.arguments.len() != 1
            || module.types[f.arguments[0].ty].inner != vector(Bi)
            || !f
                .result
                .as_ref()
                .is_some_and(|v| module.types[v.ty].inner == vector(Quad))
            || !f.local_variables.is_empty()
            || f.expressions.len() > 1024
        {
            return Err(
                "expected a bounded scene_effect(vec2f) -> vec4f with immutable locals".into(),
            );
        }
        // Test import before allowing XRG to drop an image. The linked
        // function is rebuilt against the actual destination type arena.
        let samples = params
            .map(|p| Samples::analyze(&module, f, p))
            .transpose()?;
        let mut effect = Self {
            module,
            function,
            samples,
            full_strength: false,
            cost: 0,
        };
        let mut test = Module::default();
        let linked = effect.link(&mut test, 0)?;
        // Count the imported body after inlining, including helper math.
        effect.cost = test.functions[linked].expressions.len();
        Ok(effect)
    }

    fn link(&self, m: &mut Module, index: usize) -> Result<FnId, String> {
        let f = &self.module.functions[self.function];
        let rgba = ty(m, vector(Quad));
        let uv = ty(m, vector(Bi));
        let rgb = ty(m, vector(Tri));
        let b = Builder::new(Function {
            name: Some(format!("xrs_effect_{index}")),
            result: Some(FunctionResult {
                ty: rgba,
                binding: None,
            }),
            ..Default::default()
        });
        let args = [
            b.arg(uv, None),
            b.arg(rgba, None),
            b.arg(rgb, None),
            b.arg(uv, None),
        ];
        let mut taps = vec![args[1]];
        for _ in self.offsets().iter().skip(1) {
            taps.push(b.arg(rgba, None));
        }
        let mut import = Import {
            samples: self.samples.as_ref(),
            taps,
            common: Vec::new(),
            inline_budget: 1024,
            src: &self.module,
            f,
            m,
            args,
            values: vec![None; f.expressions.len()],
        };
        for (h, expr) in f.expressions.iter() {
            if !expr.needs_pre_emit() {
                continue;
            }
            let val = match *expr {
                E::FunctionArgument(0) => args[0],
                E::Literal(x) => b.expr(E::Literal(x)),
                E::ZeroValue(t) => b.expr(E::ZeroValue(import.map_type(t)?)),
                E::Constant(c) => {
                    match self.module.global_expressions[self.module.constants[c].init] {
                        E::Literal(x) => b.expr(E::Literal(x)),
                        _ => return Err("unsupported effect constant".into()),
                    }
                }
                _ => return Err("effect reads an undeclared resource or mutable state".into()),
            };
            import.values[h.index()] = Some(val);
        }
        import.block(&b, &f.body, 0)?;
        Ok(m.functions.append(b.finish(), Span::UNDEFINED))
    }
}

struct Import<'a> {
    src: &'a Module,
    f: &'a Function,
    m: &'a mut Module,
    args: [Val; 4],
    samples: Option<&'a Samples>,
    taps: Vec<Val>,
    common: Vec<(E, Val)>,
    inline_budget: usize,
    values: Vec<Option<Val>>,
}
impl Import<'_> {
    fn pure(&mut self, b: &Builder, expr: E) -> Val {
        if self.samples.is_none() {
            return b.expr(expr);
        }
        if let Some((_, v)) = self.common.iter().rev().find(|(e, _)| *e == expr) {
            return *v;
        }
        let v = b.expr(expr.clone());
        self.common.push((expr, v));
        v
    }
    fn value(&self, id: Val) -> Result<Val, String> {
        self.values
            .get(id.index())
            .copied()
            .flatten()
            .ok_or_else(|| "effect uses a value outside its scope".into())
    }
    fn map_type(&mut self, t: Ty) -> Result<Ty, String> {
        let inner = &self.src.types[t].inner;
        if !matches!(
            inner,
            TypeInner::Scalar(_) | TypeInner::Vector { .. } | TypeInner::Matrix { .. }
        ) {
            return Err("unsupported effect type".into());
        }
        Ok(ty(self.m, inner.clone()))
    }
    fn block(&mut self, b: &Builder, body: &Block, depth: u32) -> Result<(), String> {
        if depth > 12 {
            return Err("effect nesting limit".into());
        }
        let scope = self.common.len();
        for stmt in body.iter() {
            match stmt {
                S::Emit(range) => {
                    for h in range.clone() {
                        let mut e = self.f.expressions[h].clone();
                        if let E::Compose { ty, .. } = &mut e {
                            *ty = self.map_type(*ty)?;
                        }
                        let mut invalid = false;
                        operands(&mut e, |v| match self.value(*v) {
                            Ok(mapped) => *v = mapped,
                            Err(_) => invalid = true,
                        })?;
                        if invalid {
                            return Err("unmapped effect operand".into());
                        }
                        let v = self.pure(b, e);
                        self.values[h.index()] = Some(v);
                    }
                }
                S::Call {
                    function,
                    arguments,
                    result: Some(value),
                } => {
                    let name = self.src.functions[*function].name.as_deref();
                    let v = match (name, &arguments[..]) {
                        (Some("scene_color"), [_]) if self.samples.is_some() => {
                            let i = self
                                .samples
                                .and_then(|s| s.taps[value.index()])
                                .ok_or("missing tap")?;
                            self.taps[i]
                        }
                        (Some("scene_input_size"), []) if self.samples.is_some() => self.args[3],
                        (Some("scene_color"), [coord])
                            if matches!(self.f.expressions[*coord], E::FunctionArgument(0)) =>
                        {
                            self.args[1]
                        }
                        (Some("scene_effect_parameters"), []) => self.args[2],
                        (Some("scene_size"), []) => self.args[3],
                        _ if self.samples.is_some() => {
                            let args = arguments
                                .iter()
                                .map(|&v| self.value(v))
                                .collect::<Result<Vec<_>, _>>()?;
                            self.inline_leaf(b, *function, &args)?
                        }
                        _ => return Err("unproven sampling coordinates or helper effects".into()),
                    };
                    self.values[value.index()] = Some(v);
                }
                S::Return { value: Some(v) } => b.ret(self.value(*v)?),
                S::If {
                    condition,
                    accept,
                    reject,
                } => {
                    let condition = self.value(*condition)?;
                    let accept = b.try_block(|| self.block(b, accept, depth + 1))?;
                    let reject = b.try_block(|| self.block(b, reject, depth + 1))?;
                    b.push(S::If {
                        condition,
                        accept,
                        reject,
                    });
                }
                S::Block(inner) => {
                    b.push(S::Block(b.try_block(|| self.block(b, inner, depth + 1))?))
                }
                _ => return Err("unsupported control flow or side effect in point effect".into()),
            }
        }
        self.common.truncate(scope);
        Ok(())
    }
}

// Retain binding 2's existing 48-byte prefix. Each subsequent vec4 holds
// (parameters.xyz, strength) for a stage, including the first one.
fn stage_uniforms(
    m: &mut Module,
    rgba: Ty,
    n: usize,
) -> Result<(Handle<naga::GlobalVariable>, u32), String> {
    let (id, uniform) = m
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("xr_effect_uniform"))
        .ok_or("missing effect uniforms")?;
    let TypeInner::Struct {
        mut members,
        span: 48,
    } = m.types[uniform.ty].inner.clone()
    else {
        return Err("effect uniform layout changed".into());
    };
    let first = members.len() as u32;
    for i in 0..n {
        members.push(StructMember {
            name: Some(format!("effect_{i}")),
            ty: rgba,
            binding: None,
            offset: 48 + i as u32 * 16,
        });
    }
    let extended = ty(
        m,
        TypeInner::Struct {
            members,
            span: 48 + n as u32 * 16,
        },
    );
    m.global_variables[id].ty = extended;
    Ok((id, first))
}

// The portable uniform binding budget includes the 48-byte frame header.
// Offline packages may contain any number of these independently linked runs.
fn check_stage_count(count: usize) -> Result<(), String> {
    if !(2..=(16 * 1024 - 48) / 16).contains(&count) {
        return Err("expected at least two effects fitting a 16 KiB uniform block".into());
    }
    Ok(())
}

// Specialize once at pipeline creation. The shader must reproduce the
// attachment's store conversion at every eliminated image boundary.
fn store_function(module: &mut Module, rgba: Ty, metal: bool) -> FnId {
    let b = Builder::new(Function {
        name: Some("xrs_effect_store".into()),
        result: Some(FunctionResult {
            ty: rgba,
            binding: None,
        }),
        ..Default::default()
    });
    let color = b.arg(rgba, None);
    if metal {
        b.ret(metal_half(&b, color, Quad, false));
    } else {
        let boolean = ty(module, TypeInner::Scalar(Scalar::BOOL));
        let init = module
            .global_expressions
            .append(E::Literal(naga::Literal::Bool(false)), Span::UNDEFINED);
        let setting = module.overrides.append(
            naga::Override {
                name: Some(crate::graph::tiles::TRUNCATE_STORE.into()),
                id: None,
                ty: boolean,
                init: Some(init),
            },
            Span::UNDEFINED,
        );
        b.when(b.expr(E::Override(setting)), || {
            b.ret(metal_half(&b, color, Quad, false));
        });
        b.ret(b.math(Math::QuantizeToF16, color, None, None));
    }
    module.functions.append(b.finish(), Span::UNDEFINED)
}

pub fn fuse_effects(
    effects: &[&PointEffect],
    metal: bool,
    dump: bool,
) -> Result<FusedEffects, String> {
    check_stage_count(effects.len())?;
    if effects.iter().any(|e| e.offsets().len() > 1) {
        return Err("spatial reads require a neighborhood schedule".into());
    }
    let code = lower(ffi::XRS_FUSE, dump, |block| {
        let b = xrs_ops::Builder(block);
        let mut color = b.scene()?;
        for i in 0..effects.len() {
            if i != 0 {
                color = b.materialize(b.half_color(color)?, false)?;
            }
            color = b.apply_effect(color, i as u32)?;
        }
        b.present(color)
    })?;
    let mut module = effects[0].module.clone();
    let functions = effects
        .iter()
        .enumerate()
        .map(|(i, p)| p.link(&mut module, i))
        .collect::<Result<Vec<_>, _>>()?;
    let rgba = ty(&mut module, vector(Quad));
    let store = store_function(&mut module, rgba, metal);
    let (uniform, first) = stage_uniforms(&mut module, rgba, effects.len())?;
    let frag = module
        .entry_points
        .iter()
        .position(|ep| ep.stage == ShaderStage::Fragment && ep.name == "xr_effect_fragment")
        .ok_or("missing effect fragment")?;
    let original = &module.entry_points[frag].function;
    let b = Builder::new(Function {
        arguments: original.arguments.clone(),
        result: original.result.clone(),
        ..Default::default()
    });
    let pos = b.expr(E::FunctionArgument(0));
    let size = b.call(helper(&module, "scene_size")?, vec![]);
    let uv = b.binary(Bin::Divide, b.swizzle(Bi, pos), size);
    let settings = b.global(uniform);
    let mut values = Vec::new();
    let mut applied = 0;
    let mut stores = 0;
    for (index, op) in code.ops.iter().enumerate() {
        let input = || super::operand(&values, op.a);
        let value = match op.op {
            ffi::XRS_SCENE if index == 0 => b.call(helper(&module, "scene_color")?, vec![uv]),
            ffi::XRS_HALF_COLOR if applied == stores + 1 => {
                stores += 1;
                b.call(store, vec![input()?])
            }
            ffi::XRS_APPLY_EFFECT if op.b as usize == applied && applied == stores => {
                let i = applied;
                applied += 1;
                let p = b.load(b.at(settings, first + op.b));
                let prev = input()?;
                let color = if i == 0 {
                    prev
                } else {
                    b.call(helper(&module, "xr_effect_straight_color")?, vec![prev])
                };
                let filtered = b.call(
                    *functions.get(i).ok_or("unknown point effect")?,
                    vec![uv, color, b.swizzle(Tri, p), size],
                );
                if i == 0 && !effects[i].full_strength {
                    b.call(helper(&module, "xr_effect_output")?, vec![pos, filtered])
                } else {
                    let alpha =
                        b.math(Math::Clamp, b.at(filtered, 3), Some(b.f(0.)), Some(b.f(1.)));
                    let positive = b.math(
                        Math::Max,
                        b.swizzle(Tri, filtered),
                        Some(b.splat(Tri, b.f(0.))),
                        None,
                    );
                    let output = b.compose(rgba, vec![b.mul(positive, alpha), alpha]);
                    if effects[i].full_strength {
                        output
                    } else {
                        let strength = b.at(p, 3);
                        let mix = b.math(Math::Mix, prev, Some(output), Some(strength));
                        b.expr(E::Select {
                            condition: b.binary(Bin::GreaterEqual, strength, b.f(1.)),
                            accept: output,
                            reject: mix,
                        })
                    }
                }
            }
            ffi::XRS_PRESENT
                if index + 1 == code.ops.len()
                    && applied == functions.len()
                    && stores + 1 == applied =>
            {
                b.ret(input()?);
                continue;
            }
            _ => return Err("unexpected materialization or malformed point effect chain".into()),
        };
        values.push(value);
    }
    module.entry_points[frag].function = b.finish();
    let info = validate(&module)?;
    let bindings = super::reflect(&module, &info, frag)?;
    if bindings & !0b111 != 0 || bindings & 4 == 0 {
        return Err("unexpected fused resource interface".into());
    }
    Ok(FusedEffects {
        module,
        before: code.before,
        after: code.after,
    })
}
