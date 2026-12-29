//! Standalone filter kernels plus the fused program scheduled in MLIR.
//! Arguments, storage, memory accesses, branches, barriers and writes are
//! Naga objects. The stock bloom library supplies highlight and radiance.
use super::{Builder, Code, Inst, Val, ffi, lower, operand, validate};
use crate::graph::tiles::{Chain, METAL_SAMPLE, Program, TRUNCATE_STORE};
use naga::{
    AddressSpace, BinaryOperator as Op, BuiltIn, EntryPoint, Expression as E, Function,
    FunctionResult, GlobalVariable, Handle, ImageClass, ImageDimension, MathFunction as Math,
    Module, ResourceBinding, Scalar,
    ScalarKind::{Float, Sint, Uint},
    Span, Statement as S, StorageAccess, StorageFormat, Type, TypeInner,
    VectorSize::{Bi, Quad, Tri},
};

type Ty = Handle<Type>;
type FnId = Handle<Function>;
type Global = Handle<GlobalVariable>;
const SPAN: Span = Span::UNDEFINED;

pub(super) struct Layout {
    group: [u32; 2],
    pub(super) uint3: Ty,
    pub(super) int2: Ty,
    float2: Ty,
    pub(super) float3: Ty,
    float4: Ty,
    source: Global,
    pub(super) mid: Global,
    pub(super) output: Global,
    pub(super) highlight: FnId,
    radiance: FnId,
    pub(super) store_half: FnId,
    pub(super) sample_half: FnId,
}

fn ty(m: &mut Module, inner: TypeInner) -> Ty {
    m.types.insert(Type { name: None, inner }, SPAN)
}
fn global(m: &mut Module, name: &str, ty: Ty, binding: Option<u32>) -> Global {
    m.global_variables.append(
        GlobalVariable {
            name: Some(name.to_owned()),
            ty,
            space: if binding.is_some() {
                AddressSpace::Handle
            } else {
                AddressSpace::WorkGroup
            },
            binding: binding.map(|binding| ResourceBinding { group: 0, binding }),
            init: None,
            memory_decorations: Default::default(),
        },
        SPAN,
    )
}

fn function(name: &str, result: Ty) -> Builder {
    Builder::new(Function {
        name: Some(name.into()),
        result: Some(FunctionResult {
            ty: result,
            binding: None,
        }),
        ..Default::default()
    })
}

// Keep storage and filtering precision separate. This follows the same
// measured half-float contract as the reference Metal shader.
fn precision(m: &mut Module, float3: Ty, setting: Handle<naga::Override>, sample: bool) -> FnId {
    let b = function(
        if sample {
            "xrs_sample_half"
        } else {
            "xrs_store_half"
        },
        float3,
    );
    let v = b.arg(float3, None);
    b.when(b.expr(E::Override(setting)), || {
        b.ret(metal_half(&b, v, Tri, sample));
    });
    b.ret(if sample {
        v
    } else {
        b.math(Math::QuantizeToF16, v, None, None)
    });
    m.functions.append(b.finish(), SPAN)
}

pub(super) fn metal_half(b: &Builder, v: Val, size: naga::VectorSize, sample: bool) -> Val {
    let f = |x| b.splat(size, b.f(x));
    let finite = b.math(Math::Clamp, v, Some(f(-65504.)), Some(f(65504.)));
    let bias = b.splat(size, b.u(if sample { 4096 } else { 0 }));
    let bits = b.add(b.bits(finite, Uint), bias);
    let normal = b.bits(
        b.binary(Op::And, bits, b.splat(size, b.u(0xffffe000))),
        Float,
    );
    let scaled = b.mul(finite, b.f(16777216.));
    let adjusted = if sample {
        b.add(
            scaled,
            b.mul(b.math(Math::Sign, finite, None, None), b.f(0.5)),
        )
    } else {
        scaled
    };
    let tiny = b.binary(
        Op::Divide,
        b.math(Math::Trunc, adjusted, None, None),
        f(16777216.),
    );
    let small = b.binary(
        Op::Less,
        b.math(Math::Abs, finite, None, None),
        f(0.00006103515625),
    );
    b.expr(E::Select {
        condition: small,
        accept: tiny,
        reject: normal,
    })
}
impl Layout {
    fn new(m: &mut Module, c: &Code) -> Result<Self, String> {
        let helper = |name: &str| {
            m.functions
                .iter()
                .find(|(_, f)| f.name.as_deref() == Some(name))
                .map(|(id, _)| id)
                .ok_or_else(|| format!("missing bloom function {name}"))
        };
        let (highlight, radiance) = (helper("highlight")?, helper("radiance")?);
        let source = m
            .global_variables
            .iter()
            .find(|(_, v)| {
                v.binding
                    == Some(ResourceBinding {
                        group: 0,
                        binding: 0,
                    })
            })
            .map(|(h, _)| h)
            .ok_or("missing bloom input")?;
        if c.group.contains(&0) || c.group.iter().any(|&n| n > 256) {
            return Err("invalid workgroup dimensions".into());
        }
        let boolean = ty(m, TypeInner::Scalar(Scalar::BOOL));
        let mut vector = |size, scalar| ty(m, TypeInner::Vector { size, scalar });
        let uint3 = vector(Tri, Scalar::U32);
        let int2 = vector(Bi, Scalar::I32);
        let float2 = vector(Bi, Scalar::F32);
        let float3 = vector(Tri, Scalar::F32);
        let float4 = vector(Quad, Scalar::F32);
        let storage = ty(
            m,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed: false,
                class: ImageClass::Storage {
                    format: StorageFormat::Rgba16Float,
                    access: StorageAccess::STORE,
                },
            },
        );
        let init = m
            .global_expressions
            .append(E::Literal(naga::Literal::Bool(false)), SPAN);
        let [store, sample] = [TRUNCATE_STORE, METAL_SAMPLE].map(|name| {
            m.overrides.append(
                naga::Override {
                    name: Some(name.into()),
                    id: None,
                    ty: boolean,
                    init: Some(init),
                },
                SPAN,
            )
        });
        Ok(Self {
            group: c.group,
            uint3,
            int2,
            float2,
            float3,
            float4,
            source,
            mid: global(m, "xrs_mid", storage, Some(3)),
            output: global(m, "xrs_end", storage, Some(4)),

            highlight,
            radiance,
            store_half: precision(m, float3, store, false),
            sample_half: precision(m, float3, sample, true),
        })
    }
    fn pair(&self, b: &Builder, x: i32, y: i32) -> Val {
        b.compose(self.int2, vec![b.i(x), b.i(y)])
    }
    fn tap(&self, b: &Builder, base: Val, stride: i32, offset: [i32; 2]) -> Result<Val, String> {
        let [x, y] = offset.map(|d| 2 * (stride - 1) + d);
        let (left, top) = (x.div_euclid(4), y.div_euclid(4));
        let (fx, fy) = (x.rem_euclid(4), y.rem_euclid(4));
        let image = b.global(self.source);
        if fx == 0 && fy == 0 {
            let mut coord = b.add(base, self.pair(b, left, top));
            if !(0..stride).contains(&left) || !(0..stride).contains(&top) {
                let last = b.sub(b.cast(b.size(image), Sint), self.pair(b, 1, 1));
                coord = b.math(Math::Clamp, coord, Some(self.pair(b, 0, 0)), Some(last));
            }
            let v = b.expr(E::ImageLoad {
                image,
                coordinate: coord,
                array_index: None,
                sample: None,
                level: Some(b.i(0)),
            });
            Ok(b.swizzle(Tri, v))
        } else {
            let delta = b.compose(
                self.float2,
                vec![b.f((x + 2) as f32 / 4.), b.f((y + 2) as f32 / 4.)],
            );
            let uv = b.binary(
                Op::Divide,
                b.add(b.cast(base, Float), delta),
                b.cast(b.size(image), Float),
            );
            Ok(b.call(self.radiance, vec![uv]))
        }
    }

    fn filter(&self, m: &mut Module, name: &str, ops: &[Inst]) -> Result<FnId, String> {
        let (out, body) = ops.split_last().ok_or("empty XRS filter")?;
        let stride = out.b as i32;
        if out.op != ffi::XRS_FILTER || !(1..=2).contains(&stride) {
            return Err("invalid filter stride".into());
        }
        let b = function(name, self.float3);
        let base = b.mul(b.arg(self.int2, None), b.splat(Bi, b.i(stride)));
        let mut values = Vec::with_capacity(body.len());
        for op in body {
            let arg = || operand(&values, op.a);
            let value = match op.op {
                ffi::XRS_TAP => self.tap(&b, base, stride, [op.a as i32, op.b as i32])?,
                ffi::XRS_HIGHLIGHT => b.call(self.highlight, vec![arg()?]),
                ffi::XRS_ADD => b.add(arg()?, operand(&values, op.b)?),
                ffi::XRS_MUL => b.mul(arg()?, operand(&values, op.b)?),
                ffi::XRS_GAIN => b.mul(arg()?, b.f(op.b as f32 / 256.)),
                _ => return Err("unexpected filter operation".into()),
            };
            b.name(value, format!("v{}", values.len()));
            values.push(value);
        }
        b.ret(operand(&values, out.a)?);
        Ok(m.functions.append(b.finish(), SPAN))
    }
    pub(super) fn store(&self, b: &Builder, image: Val, coordinate: Val, rgb: Val) {
        b.push(S::ImageStore {
            image,
            coordinate,
            array_index: None,
            value: b.compose(self.float4, vec![rgb, b.f(1.)]),
        });
    }
    pub(super) fn entry(&self, m: &mut Module, name: &str, b: Builder) {
        b.push(S::Return { value: None });
        m.entry_points.push(EntryPoint {
            name: name.into(),
            stage: naga::ShaderStage::Compute,
            early_depth_test: None,
            workgroup_size: [self.group[0], self.group[1], 1],
            workgroup_size_overrides: None,
            function: b.finish(),
            mesh_info: None,
            task_payload: None,
            incoming_ray_payload: None,
        });
    }
    fn split(&self, m: &mut Module, name: &str, target: Global, filter: FnId) {
        let b = Builder::default();
        let gid = b.arg(self.uint3, Some(BuiltIn::GlobalInvocationId));
        let coord = b.swizzle(Bi, gid);
        let image = b.global(target);
        b.when(b.all(b.binary(Op::Less, coord, b.size(image))), || {
            let color = b.call(filter, vec![b.cast(coord, Sint)]);
            self.store(&b, image, coord, color);
        });
        self.entry(m, name, b);
    }
}

pub fn tiles(
    chain: Chain,
    lanes: u32,
    bytes: u32,
    library: &Module,
    dump: bool,
) -> Result<Program, String> {
    let code = lower(ffi::XRS_TILE, dump, |root| {
        super::super::tiles::declare(crate::xrs_ops::Builder(root), chain, lanes, bytes)
    })?;
    let (first, second) = code.ops.split_at(
        code.ops
            .iter()
            .position(|i| i.op == ffi::XRS_FILTER)
            .ok_or("missing first stage")?
            + 1,
    );
    let mut m = library.clone();
    m.entry_points.clear();
    let layout = Layout::new(&mut m, &code)?;
    let a = layout.filter(&mut m, "xrs_a", first)?;
    let b = layout.filter(&mut m, "xrs_b", second)?;
    layout.split(&mut m, "xrs_first", layout.mid, a);
    layout.split(&mut m, "xrs_second", layout.output, b);
    layout.fused(&mut m, a, &code)?;
    let info = validate(&m)?;
    let mut bindings = [0u32; 3];
    for (index, mask) in bindings.iter_mut().enumerate() {
        *mask = super::reflect(&m, &info, index)?;
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    code.group.hash(&mut hash);
    for op in &code.ops {
        // Bindgen uses a signed C enum on Windows. Hash the same four words everywhere.
        [op.op as u32, op.a, op.b, op.c].hash(&mut hash);
    }
    for step in &code.steps {
        (step.tag, step.args).hash(&mut hash);
    }
    Ok(Program {
        candidates: code.candidates,
        fingerprint: hash.finish(),
        shader: m,
        group: code.group,
        shared_bytes: code.shared_bytes,
        taps: code.taps,
        bindings,
        before: code.before,
        after: code.after,
        optimize_ns: code.optimize_ns,
    })
}

/// A fused sequence writes only its final output. The source and all
/// intermediate extents must divide exactly by the cumulative stride.
pub struct Cascade {
    pub shader: Module,
    pub group: [u32; 2],
    pub shared_bytes: u32,
    pub bindings: u32,
    pub after: String,
    divisor: u32,
}
impl Cascade {
    pub fn dispatch(&self, size: [u32; 2]) -> Option<[u32; 2]> {
        if size
            .iter()
            .any(|&n| n == 0 || !n.is_multiple_of(self.divisor))
        {
            return None;
        }
        Some(std::array::from_fn(|i| {
            (size[i] / self.divisor).div_ceil(self.group[i])
        }))
    }
}
pub fn cascade(
    filters: &[crate::graph::tiles::Filter],
    lanes: u32,
    bytes: u32,
    library: &Module,
    dump: bool,
) -> Result<Cascade, String> {
    cascade_with_output(filters, false, lanes, bytes, library, dump)
}

/// Optionally retain the first stage for a graph export or another consumer.
/// Binding 3 then receives its full resolution output and 4 the final result.
pub fn cascade_with_output(
    filters: &[crate::graph::tiles::Filter],
    keep_first: bool,
    lanes: u32,
    bytes: u32,
    library: &Module,
    dump: bool,
) -> Result<Cascade, String> {
    if !(2..=7).contains(&filters.len()) {
        return Err("expected two to seven image filters".into());
    }
    let code = lower(ffi::XRS_TILE, dump, |root| {
        super::super::tiles::sequence(
            crate::xrs_ops::Builder(root),
            filters,
            keep_first,
            lanes,
            bytes,
        )
    })?;
    let first = code
        .ops
        .iter()
        .position(|i| i.op == ffi::XRS_FILTER)
        .ok_or("missing filter")?;
    let mut m = library.clone();
    m.entry_points.clear();
    let layout = Layout::new(&mut m, &code)?;
    let a = layout.filter(&mut m, "xrs_a", &code.ops[..=first])?;
    layout.fused(&mut m, a, &code)?;
    let info = validate(&m)?;
    let bindings = super::reflect(&m, &info, 0)?;
    if (bindings & (1 << 3) != 0) != keep_first || bindings & (1 << 4) == 0 {
        return Err("cascade image bindings disagree with graph consumers".into());
    }
    Ok(Cascade {
        shader: m,
        group: code.group,
        shared_bytes: code.shared_bytes,
        bindings,
        after: code.after,
        divisor: filters.iter().map(|f| f.stride()).product(),
    })
}
