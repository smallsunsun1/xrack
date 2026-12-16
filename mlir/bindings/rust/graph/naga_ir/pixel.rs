//! Lower each surviving image boundary to a fragment entry. Every stage
//! follows the SSA slice up to its inputs, never through a stored image.
use super::{Builder, Inst, Val, entry, ffi, helper, reflect, ty, validate};
use naga::{
    AddressSpace, Binding, BuiltIn, Expression as E, FunctionResult, GlobalVariable, Handle,
    ImageClass, ImageDimension, MathFunction, Module, ResourceBinding, Scalar, ScalarKind,
    ShaderStage, Span, TypeInner,
    VectorSize::{Bi, Quad, Tri},
};
const FIRST: u32 = 9;
type Image = Handle<GlobalVariable>;

fn stage(
    m: &mut Module,
    ops: &[Inst],
    images: &[Option<Image>],
    result: u32,
    index: usize,
) -> Result<(), String> {
    let mut used = vec![false; ops.len()];
    *used
        .get_mut(result as usize)
        .ok_or("missing fragment result")? = true;
    for (i, op) in ops.iter().enumerate().rev() {
        if !used[i] {
            continue;
        }
        let arity = match op.op {
            ffi::XRS_MATERIALIZE
            | ffi::XRS_OFFSET
            | ffi::XRS_SCENE
            | ffi::XRS_BLOOM
            | ffi::XRS_FLARE
            | ffi::XRS_BLACK => 0,
            ffi::XRS_RGB | ffi::XRS_ALPHA | ffi::XRS_ENCODE | ffi::XRS_LUT | ffi::XRS_GRADE => 1,
            ffi::XRS_ADD | ffi::XRS_MUL | ffi::XRS_SCALE | ffi::XRS_PACK | ffi::XRS_DISPLAY => 2,
            ffi::XRS_DISPLAY_BLOOM => 3,
            _ => return Err("unexpected pixel instruction".into()),
        };
        for arg in [op.a, op.b, op.c].into_iter().take(arity) {
            *used[..i]
                .get_mut(arg as usize)
                .ok_or("invalid pixel dependency")? = true;
        }
    }
    let rgba = ty(
        m,
        TypeInner::Vector {
            size: Quad,
            scalar: Scalar::F32,
        },
    );
    let pair = ty(
        m,
        TypeInner::Vector {
            size: Bi,
            scalar: Scalar::I32,
        },
    );
    let b = Builder::new(naga::Function {
        result: Some(FunctionResult {
            ty: rgba,
            binding: Some(Binding::Location {
                location: 0,
                interpolation: None,
                sampling: None,
                blend_src: None,
                per_primitive: false,
            }),
        }),
        ..Default::default()
    });
    let position = b.arg(rgba, Some(BuiltIn::Position { invariant: false }));
    let xy = b.swizzle(Bi, position);
    let mut values: Vec<Option<Val>> = vec![None; ops.len()];
    let image = |i: usize| {
        images
            .get(i)
            .copied()
            .flatten()
            .ok_or("missing materialized pixel input")
    };
    for (i, op) in ops.iter().enumerate() {
        if !used[i] {
            continue;
        }
        let val = |id: u32| {
            values
                .get(id as usize)
                .copied()
                .flatten()
                .ok_or("invalid pixel value")
        };
        let a = || val(op.a);
        let rhs = || val(op.b);
        let v = match op.op {
            ffi::XRS_MATERIALIZE | ffi::XRS_OFFSET => {
                let offset = op.op == ffi::XRS_OFFSET;
                let texture = b.global(image(if offset { op.a as usize } else { i })?);
                let mut coord = b.cast(xy, ScalarKind::Sint);
                if offset {
                    let (x, y) = (op.b as i32, op.c as i32);
                    if x.unsigned_abs() > 65535 || y.unsigned_abs() > 65535 {
                        return Err("pixel offset exceeds limit".into());
                    }
                    let delta = b.compose(pair, vec![b.i(x), b.i(y)]);
                    let high = b.sub(
                        b.cast(b.size(texture), ScalarKind::Sint),
                        b.splat(Bi, b.i(1)),
                    );
                    coord = b.math(
                        MathFunction::Clamp,
                        b.add(coord, delta),
                        Some(b.splat(Bi, b.i(0))),
                        Some(high),
                    );
                }
                b.expr(E::ImageLoad {
                    image: texture,
                    coordinate: coord,
                    array_index: None,
                    sample: None,
                    level: Some(b.i(0)),
                })
            }
            ffi::XRS_SCENE => b.call(helper(m, "scene_sample")?, vec![xy]),
            ffi::XRS_BLOOM | ffi::XRS_FLARE => {
                let f = helper(
                    m,
                    if op.op == ffi::XRS_BLOOM {
                        "bloom_glow"
                    } else {
                        "flare_glow"
                    },
                )?;
                b.compose(rgba, vec![b.call(f, vec![position]), b.f(0.)])
            }
            ffi::XRS_BLACK => b.expr(E::ZeroValue(rgba)),
            ffi::XRS_DISPLAY => b.call(
                helper(m, "display_sample")?,
                vec![a()?, b.swizzle(Tri, rhs()?)],
            ),
            ffi::XRS_DISPLAY_BLOOM => b.call(
                helper(m, "display_with_bloom")?,
                vec![a()?, b.swizzle(Tri, rhs()?), b.swizzle(Tri, val(op.c)?)],
            ),
            ffi::XRS_GRADE => b.call(helper(m, "xrs_grade")?, vec![a()?]),
            ffi::XRS_LUT => b.call(helper(m, "lut_color")?, vec![a()?]),
            ffi::XRS_ENCODE => b.call(helper(m, "encode_composite")?, vec![a()?, xy]),
            ffi::XRS_RGB => b.swizzle(Tri, a()?),
            ffi::XRS_ALPHA => b.at(a()?, 3),
            ffi::XRS_PACK => b.compose(rgba, vec![a()?, rhs()?]),
            ffi::XRS_ADD => b.add(a()?, rhs()?),
            ffi::XRS_MUL | ffi::XRS_SCALE => b.mul(a()?, rhs()?),
            _ => return Err("unsupported pixel operation".into()),
        };
        b.name(v, format!("v{i}"));
        values[i] = Some(v);
    }
    b.ret(values[result as usize].ok_or("missing pixel output")?);
    entry(
        m,
        &format!("xrs_pixel_{index}"),
        b.finish(),
        ShaderStage::Fragment,
        [0; 3],
    );
    Ok(())
}

pub(in crate::graph) fn fragments(
    library: &Module,
    ops: &[Inst],
) -> Result<(Module, Vec<u32>), String> {
    let mut module = library.clone();
    module
        .entry_points
        .retain(|entry| entry.stage == ShaderStage::Vertex);
    let first = module.entry_points.len();
    let mut images = vec![None; ops.len()];
    let texture = ty(
        &mut module,
        TypeInner::Image {
            dim: ImageDimension::D2,
            arrayed: false,
            class: ImageClass::Sampled {
                kind: ScalarKind::Float,
                multi: false,
            },
        },
    );
    let mut count = 0;
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op.op, ffi::XRS_MATERIALIZE | ffi::XRS_PRESENT) {
            continue;
        }
        stage(&mut module, &ops[..i], &images, op.a, count)?;
        if op.op == ffi::XRS_MATERIALIZE {
            let binding = FIRST + count as u32;
            if binding >= 32 {
                return Err("pixel graph exceeds binding mask".into());
            }
            images[i] = Some(module.global_variables.append(
                GlobalVariable {
                    name: Some(format!("xrs_image_{count}")),
                    ty: texture,
                    space: AddressSpace::Handle,
                    binding: Some(ResourceBinding { group: 0, binding }),
                    init: None,
                    memory_decorations: Default::default(),
                },
                Span::UNDEFINED,
            ));
        }
        count += 1;
    }
    let info = validate(&module)?;
    let masks = (first..first + count)
        .map(|i| reflect(&module, &info, i))
        .collect::<Result<_, _>>()?;
    Ok((module, masks))
}
