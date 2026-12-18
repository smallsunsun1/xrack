//! Cross-pass specialization for the renderer's standard material library.
//! The producer certifies one cluster word and a uniform planar PCF layout.
//! Keep the original atlas mapping and comparison helpers (including seams).
use std::cell::RefCell;
use wgpu::naga::{
    self, BinaryOperator as Bin, Expression as E, Function, Handle, Literal, MathFunction as Math,
    Module, ScalarKind, Span, Statement as S, TypeInner, VectorSize,
};

pub(in crate::scene3d) fn parse_wgsl(source: &str) -> Result<Module, String> {
    let m = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    validate(&m)?;
    Ok(m)
}
fn validate(m: &Module) -> Result<(), String> {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(m)
        .map(|_| ())
        .map_err(|e| format!("forward shader validation: {e:?}"))
}
fn helper(m: &Module, name: &str) -> Result<Handle<Function>, String> {
    m.functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some(name))
        .map(|(h, _)| h)
        .ok_or_else(|| format!("missing forward helper {name}"))
}

// Build only the replaced function body. The host module owns every
// signature, resource, constant and original comparison helper.
type Value = Handle<E>;
struct Builder(RefCell<Function>);
impl Builder {
    fn new(f: Function) -> Self {
        Self(RefCell::new(f))
    }
    fn finish(self) -> Function {
        self.0.into_inner()
    }
    fn push(&self, s: S) {
        self.0.borrow_mut().body.push(s, Span::UNDEFINED);
    }
    fn expr(&self, e: E) -> Value {
        let emit = !e.needs_pre_emit() && !matches!(e, E::CallResult(_));
        let mut f = self.0.borrow_mut();
        let start = f.expressions.len();
        let h = f.expressions.append(e, Span::UNDEFINED);
        if emit {
            let range = f.expressions.range_from(start);
            f.body.push(S::Emit(range), Span::UNDEFINED);
        }
        h
    }
    fn arg(&self, ty: Handle<naga::Type>, binding: Option<naga::Binding>) -> Value {
        let i = self.0.borrow().arguments.len();
        self.0.borrow_mut().arguments.push(naga::FunctionArgument {
            name: None,
            ty,
            binding,
        });
        self.expr(E::FunctionArgument(i as u32))
    }
    fn when(&self, condition: Value, accept: impl FnOnce()) {
        let saved = std::mem::take(&mut self.0.borrow_mut().body);
        accept();
        let accept = std::mem::replace(&mut self.0.borrow_mut().body, saved);
        self.push(S::If {
            condition,
            accept,
            reject: naga::Block::new(),
        })
    }
    fn ret(&self, v: Value) {
        self.push(S::Return { value: Some(v) })
    }
    fn call(&self, function: Handle<Function>, arguments: Vec<Value>) -> Value {
        let h = self.expr(E::CallResult(function));
        self.push(S::Call {
            function,
            arguments,
            result: Some(h),
        });
        h
    }
    fn u(&self, n: u32) -> Value {
        self.expr(E::Literal(Literal::U32(n)))
    }
    fn f(&self, n: f32) -> Value {
        self.expr(E::Literal(Literal::F32(n)))
    }
    fn i(&self, n: i32) -> Value {
        self.expr(E::Literal(Literal::I32(n)))
    }
    fn binary(&self, op: Bin, left: Value, right: Value) -> Value {
        self.expr(E::Binary { op, left, right })
    }
    fn add(&self, a: Value, b: Value) -> Value {
        self.binary(Bin::Add, a, b)
    }
    fn mul(&self, a: Value, b: Value) -> Value {
        self.binary(Bin::Multiply, a, b)
    }
    fn global(&self, v: Handle<naga::GlobalVariable>) -> Value {
        self.expr(E::GlobalVariable(v))
    }
    fn load(&self, pointer: Value) -> Value {
        self.expr(E::Load { pointer })
    }
    fn index(&self, base: Value, index: Value) -> Value {
        self.expr(E::Access { base, index })
    }
    fn at(&self, base: Value, index: u32) -> Value {
        self.expr(E::AccessIndex { base, index })
    }
    fn math(&self, fun: Math, arg: Value, arg1: Option<Value>, arg2: Option<Value>) -> Value {
        self.expr(E::Math {
            fun,
            arg,
            arg1,
            arg2,
            arg3: None,
        })
    }
    fn cast(&self, expr: Value, kind: ScalarKind) -> Value {
        self.expr(E::As {
            expr,
            kind,
            convert: Some(4),
        })
    }
    fn splat(&self, size: VectorSize, value: Value) -> Value {
        self.expr(E::Splat { size, value })
    }
}
fn body(f: &Function) -> Builder {
    Builder::new(Function {
        name: f.name.clone(),
        result: f.result.clone(),
        ..Default::default()
    })
}

/// The caller must bind at most 32 lights and all active shadow slots must
/// use this many unrotated taps with positive texel radii. Never use this
/// entry for an arbitrary material library or a different light layout.
#[cfg(test)]
pub fn specialize_receiver(m: Module, taps: u8) -> Result<Module, String> {
    specialize_material_receiver(m, taps, false, false)
}

/// Also eliminate per-material scope checks only when every participating
/// light has global scope. The caller separates these in the pipeline cache.
pub fn specialize_material_receiver(
    mut m: Module,
    taps: u8,
    global: bool,
    single: bool,
) -> Result<Module, String> {
    if global {
        let id = helper(&m, "light_reaches")?;
        let f = &m.functions[id];
        if f.arguments.len() != 2 {
            return Err("unrecognized material light scope".into());
        }
        let b = body(f);
        for a in &f.arguments {
            b.arg(a.ty, None);
        }
        b.ret(b.expr(E::Literal(Literal::Bool(true))));
        m.functions[id] = b.finish();
    }
    if !matches!(taps, 4 | 8 | 16) {
        return Err("unsupported planar sample count".into());
    }
    let next = helper(&m, "next_light")?;
    let f = &m.functions[next];
    let [bits, start, count] = f.arguments.as_slice() else {
        return Err("bad cluster signature".into());
    };
    let b = body(f);
    let bits = b.arg(bits.ty, None);
    let start = b.arg(start.ty, None);
    let count = b.arg(count.ty, None);
    b.when(
        b.binary(
            Bin::LogicalOr,
            b.binary(Bin::LessEqual, count, b.u(16)),
            b.binary(Bin::GreaterEqual, start, count),
        ),
        || b.ret(start),
    );
    // The one-projector shader remains valid when a moving emitter makes
    // the scene cross 32 lights. Keep the common case on a single word.
    if single {
        // The 33rd light is either the successor of the last set bit
        // or absent. Never shift by 32, even in a discarded select arm.
        if std::env::var_os("XRACK_LIGHT_TAIL").is_none_or(|v| v != "0") {
            b.when(b.binary(Bin::Equal, count, b.u(33)), || {
                let low = b.binary(
                    Bin::And,
                    b.at(bits, 0),
                    b.binary(
                        Bin::ShiftLeft,
                        b.u(u32::MAX),
                        b.binary(Bin::And, start, b.u(31)),
                    ),
                );
                let has_low = b.binary(
                    Bin::LogicalAnd,
                    b.binary(Bin::Less, start, b.u(32)),
                    b.binary(Bin::NotEqual, low, b.u(0)),
                );
                let last = b.binary(
                    Bin::Subtract,
                    count,
                    b.binary(Bin::And, b.at(bits, 1), b.u(1)),
                );
                b.ret(b.expr(E::Select {
                    condition: has_low,
                    accept: b.math(Math::CountTrailingZeros, low, None, None),
                    reject: last,
                }));
            });
        }
        b.when(b.binary(Bin::Greater, count, b.u(32)), || {
            // Most lights are local. In a two-word grid neighbouring pixels
            // often move into the upper word at different times. Compute the
            // next index without a per-pixel branch between the words.
            if std::env::var_os("XRACK_LIGHT_PAIR").is_none_or(|v| v != "0") {
                b.when(b.binary(Bin::LessEqual, count, b.u(64)), || {
                    let mask = b.binary(
                        Bin::ShiftLeft,
                        b.u(u32::MAX),
                        b.binary(Bin::And, start, b.u(31)),
                    );
                    let first = b.binary(Bin::Less, start, b.u(32));
                    let lo = b.expr(E::Select {
                        condition: first,
                        accept: b.binary(Bin::And, b.at(bits, 0), mask),
                        reject: b.u(0),
                    });
                    let hi = b.binary(
                        Bin::And,
                        b.at(bits, 1),
                        b.expr(E::Select {
                            condition: first,
                            accept: b.u(u32::MAX),
                            reject: mask,
                        }),
                    );
                    // Select the non-empty word before the bit scan. Computing
                    // both scans and selecting their results doubles the work
                    // for every visited light on targets without predication.
                    let low = b.binary(Bin::NotEqual, lo, b.u(0));
                    let word = b.expr(E::Select {
                        condition: low,
                        accept: lo,
                        reject: hi,
                    });
                    let offset = b.expr(E::Select {
                        condition: low,
                        accept: b.u(0),
                        reject: b.u(32),
                    });
                    let next = b.add(offset, b.math(Math::CountTrailingZeros, word, None, None));
                    // countTrailingZeros(0) is 32, so an empty high word
                    // yields 64, the exclusive end of this representation.
                    b.ret(b.math(Math::Min, next, Some(count), None));
                });
            }
            for word in 0..4 {
                if word == 2 {
                    // The two-word grid has no live bits above light 63.
                    b.when(b.binary(Bin::LessEqual, count, b.u(64)), || b.ret(count));
                }
                let base = b.u(32 * word);
                b.when(b.binary(Bin::Less, start, b.u(32 * (word + 1))), || {
                    let shift = b.binary(
                        Bin::Subtract,
                        b.math(Math::Max, start, Some(base), None),
                        base,
                    );
                    let rest = b.binary(
                        Bin::And,
                        b.at(bits, word),
                        b.binary(Bin::ShiftLeft, b.u(u32::MAX), shift),
                    );
                    b.when(b.binary(Bin::NotEqual, rest, b.u(0)), || {
                        let index = b.add(base, b.math(Math::CountTrailingZeros, rest, None, None));
                        b.ret(b.math(Math::Min, index, Some(count), None));
                    });
                });
            }
            b.ret(count);
        });
    }
    let word = b.binary(
        Bin::And,
        b.at(bits, 0),
        b.binary(Bin::ShiftLeft, b.u(u32::MAX), start),
    );
    b.ret(b.math(
        Math::Min,
        b.math(Math::CountTrailingZeros, word, None, None),
        Some(count),
        None,
    ));
    m.functions[next] = b.finish();

    let id = helper(&m, "sample_planar_shadow")?;
    let f = &m.functions[id];
    let [map, sampling, world, face] = f.arguments.as_slice() else {
        return Err("bad receiver signature".into());
    };
    let b = body(f);
    let map = b.arg(map.ty, None);
    let sampling = b.arg(sampling.ty, None);
    let world = b.arg(world.ty, None);
    let face = b.arg(face.ty, None);
    let shadows = m
        .global_variables
        .iter()
        .find(|(_, g)| g.name.as_deref() == Some("shadows"))
        .map(|(id, _)| id)
        .ok_or("missing atlas")?;
    let TypeInner::Struct { members, .. } = &m.types[m.global_variables[shadows].ty].inner else {
        return Err("not an atlas".into());
    };
    let tiles = members
        .iter()
        .position(|v| v.name.as_deref() == Some("tiles"))
        .ok_or("missing tiles")?;
    let offset = m
        .constants
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("SHADOW_OFFSETS"))
        .map(|(h, _)| h)
        .ok_or("missing PCF offsets")?;
    let coords = helper(&m, "shadow_coordinate")?;
    let compare = helper(&m, "compare_filtered")?;
    let fixed = single && std::env::var_os("XRACK_SINGLE_PROJECTOR").is_none_or(|v| v != "0");
    let planar = b.expr(E::Literal(Literal::Bool(false)));
    let coordinate = if fixed {
        b.call(
            helper(&m, "project_shadow")?,
            vec![
                world,
                b.i(0),
                b.at(sampling, 3),
                planar,
                b.splat(VectorSize::Bi, b.f(0.0)),
            ],
        )
    } else {
        b.call(coords, vec![map, world, face, planar, b.at(sampling, 3)])
    };
    let layer = b.at(coordinate, 2);
    b.when(b.binary(Bin::Less, layer, b.i(0)), || b.ret(b.f(1.)));
    let tile = b.load(b.index(
        b.at(b.global(shadows), tiles as u32),
        if fixed { b.i(0) } else { layer },
    ));
    let radius = b.splat(
        VectorSize::Bi,
        b.binary(
            Bin::Divide,
            b.at(sampling, 1),
            b.cast(b.at(tile, 2), ScalarKind::Float),
        ),
    );
    let uv = b.at(coordinate, 0);
    let reference = b.at(coordinate, 1);
    let offsets = b.expr(E::Constant(offset));
    // A whole uncompressed layer needs no manual interpolation or
    // subrectangle clamp. Keep exactly the same PCF offsets and sum order.
    let direct = if single {
        Some((
            b.global(resource(&m, "shadow_depth")?),
            b.global(resource(&m, "shadow_sampler")?),
        ))
    } else {
        None
    };
    let mut sum = b.f(0.);
    for i in 0..u32::from(taps) {
        let at = b.add(uv, b.mul(radius, b.at(offsets, i)));
        let sample = if let Some((image, sampler)) = direct {
            b.expr(E::ImageSample {
                image,
                sampler,
                gather: None,
                coordinate: at,
                array_index: Some(b.i(0)),
                offset: None,
                level: naga::SampleLevel::Zero,
                depth_ref: Some(reference),
                clamp_to_edge: false,
            })
        } else {
            b.call(compare, vec![at, reference, tile])
        };
        sum = b.add(sum, sample);
    }
    b.ret(b.binary(Bin::Divide, sum, b.f(f32::from(taps))));
    m.functions[id] = b.finish();
    if single {
        one_projector(&mut m, id)?;
    }
    validate(&m)?;
    Ok(m)
}

fn resource(m: &Module, name: &str) -> Result<Handle<naga::GlobalVariable>, String> {
    m.global_variables
        .iter()
        .find(|(_, g)| g.name.as_deref() == Some(name))
        .map(|(id, _)| id)
        .ok_or_else(|| format!("missing {name}"))
}
fn member(m: &Module, ty: Handle<naga::Type>, name: &str) -> Result<u32, String> {
    let TypeInner::Struct { members, .. } = &m.types[ty].inner else {
        return Err(format!("expected struct with {name}"));
    };
    members
        .iter()
        .position(|a| a.name.as_deref() == Some(name))
        .map(|idx| idx as u32)
        .ok_or_else(|| format!("missing field {name}"))
}

fn one_projector(m: &mut Module, planar: Handle<Function>) -> Result<(), String> {
    let id = helper(m, "world_shadow_visibility")?;
    let f = &m.functions[id];
    let [light_arg, world_arg] = f.arguments.as_slice() else {
        return Err("bad visibility signature".into());
    };
    let b = body(f);
    let light = b.arg(light_arg.ty, None);
    let world = b.arg(world_arg.ty, None);
    let slot = b.at(b.at(light, member(m, light_arg.ty, "radiance")?), 3);
    b.when(b.binary(Bin::Less, slot, b.f(0.5)), || b.ret(b.f(1.)));
    let first = |name, key| -> Result<Value, String> {
        let g = resource(m, name)?;
        let k = member(m, m.global_variables[g].ty, key)?;
        Ok(b.load(b.at(b.at(b.global(g), k), 0)))
    };
    let sampling = first("lighting", "shadow_sampling")?;
    let strength = b.at(sampling, 0);
    b.when(b.binary(Bin::LessEqual, strength, b.f(0.)), || {
        b.ret(b.f(1.))
    });
    let map = first("shadows", "maps")?;
    let visibility = b.call(planar, vec![map, sampling, world, b.u(0)]);
    b.ret(b.math(Math::Mix, b.f(1.), Some(visibility), Some(strength)));
    m.functions[id] = b.finish();
    Ok(())
}
