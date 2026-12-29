//! Lower the XRS producer windows to either a cooperative compute kernel
//! or a bounded fragment expression. Both consume the same validated taps.
use super::*;
use naga::{
    AddressSpace, ArraySize, BuiltIn, GlobalVariable, ImageClass, ResourceBinding, ScalarKind,
    StorageAccess, StorageFormat,
};
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeighborhoodPath {
    Raster,
    Compute,
}

#[derive(Clone, Copy, Debug)]
pub struct TileLimit {
    pub lanes: u32,
    pub bytes: u32,
}

pub struct Neighborhood {
    pub module: Module,
    pub group: [u32; 2],
    pub shared_bytes: u32,
    pub barriers: usize,
    pub replay_work: usize,
    pub before: String,
    pub after: String,
}

struct Phase {
    first: usize,
    count: usize,
    span: [u32; 2],
    pad: [u32; 2],
    array: Option<Handle<GlobalVariable>>,
}

fn schedule(
    effects: &[&PointEffect],
    limit: TileLimit,
    dump: bool,
) -> Result<(super::super::Code, Vec<Phase>), String> {
    check_stage_count(effects.len())?;
    let mut starts = vec![0];
    for (i, e) in effects.iter().enumerate().skip(1) {
        if e.offsets().len() > 1 {
            starts.push(i);
        }
    }
    // TileFilters bounds the number of spatial windows. A point tail does
    // not introduce a producer window, a halo or an additional barrier.
    if starts.len() > 8 {
        return Err("split this chain into smaller spatial windows".into());
    }
    starts.push(effects.len());
    let code = lower(ffi::XRS_EFFECT_WINDOWS, dump, |root| {
        let b = xrs_ops::Builder(root);
        let mut image = b.image_in(limit.lanes, limit.bytes)?;
        for span in starts.windows(2) {
            let taps = effects[span[0]]
                .offsets()
                .iter()
                .map(|&[x, y]| b.neighbor(image, x as u32, y as u32))
                .collect::<Result<Vec<_>, _>>()?;
            image = b.effect_window(&taps, span[0] as u32, (span[1] - span[0]) as u32)?;
        }
        Ok(())
    })?;
    let mut ops = code.ops.iter();
    let mut phases = Vec::new();
    for span in starts.windows(2) {
        let region = ops.next().ok_or("missing effect window")?;
        if region.op != ffi::XRS_REGION
            || region.a as usize != span[0]
            || region.b as usize != span[1] - span[0]
            || region.c as usize != effects[span[0]].offsets().len()
        {
            return Err("mismatched effect window".into());
        }
        let mut phase = Phase {
            first: span[0],
            count: span[1] - span[0],
            span: code.group,
            pad: [0; 2],
            array: None,
        };
        if span[1] != effects.len() {
            let window = ops.next().ok_or("missing producer span")?;
            if window.op != ffi::XRS_PADDING {
                return Err("expected producer span".into());
            }
            phase.span = [window.a, window.b];
            phase.pad = [window.c & 65535, window.c >> 16];
        }
        phases.push(phase);
    }
    // Verify every axis and the aggregate allocation before disabling clears.
    if ops.next().is_some()
        || code.group.contains(&0)
        || code.group.iter().any(|&n| n > 32)
        || code.group[0] * code.group[1] > limit.lanes
    {
        return Err("invalid tile shape".into());
    }
    let mut bytes = 0;
    for pair in phases.windows(2) {
        for a in 0..2 {
            let offsets = effects[pair[1].first].offsets();
            let lo = offsets.iter().map(|v| v[a]).min().ok_or("empty taps")?;
            let hi = offsets.iter().map(|v| v[a]).max().ok_or("empty taps")?;
            if pair[0].span[a] > 256
                || pair[0].pad[a] > 256
                || pair[0].span[a] != pair[1].span[a] + (hi - lo) as u32
                || pair[0].pad[a] != pair[1].pad[a] + (-lo) as u32
            {
                return Err("invalid halo".into());
            }
        }
        bytes += pair[0].span[0] * pair[0].span[1] * 16;
    }
    if bytes != code.shared_bytes || bytes > limit.bytes {
        return Err("invalid shared allocation".into());
    }
    Ok((code, phases))
}

// Inline straight-line functions, reusing equal expressions across the
// inlined calls in one scope. Conditional functions retain their own CFG.
fn inline(
    m: &Module,
    b: &Builder,
    func: FnId,
    args: Vec<Val>,
    memo: &mut Vec<(E, Val)>,
) -> Result<Val, String> {
    let f = &m.functions[func];
    let Some((
        S::Return {
            value: Some(result),
        },
        prefix,
    )) = f.body.split_last()
    else {
        return Ok(b.call(func, args));
    };
    if !prefix.iter().all(|s| matches!(s, S::Emit(_))) {
        return Ok(b.call(func, args));
    }
    let mut values = Vec::new();
    for (_, expr) in f.expressions.iter() {
        let mut e = expr.clone();
        let v = match e {
            E::FunctionArgument(i) => *args.get(i as usize).ok_or("missing inline argument")?,
            E::Literal(_) | E::ZeroValue(_) => b.expr(e),
            _ => {
                let mut bad = false;
                operands(&mut e, |v| {
                    if let Some(old) = values.get(v.index()) {
                        *v = *old;
                    } else {
                        bad = true;
                    }
                })?;
                if bad {
                    return Err("invalid inline scope".into());
                }
                if let Some((_, v)) = memo.iter().rev().find(|(prev, _)| *prev == e) {
                    *v
                } else {
                    let v = b.expr(e.clone());
                    if memo.len() < 512 {
                        memo.push((e, v));
                    }
                    v
                }
            }
        };
        values.push(v);
    }
    values
        .get(result.index())
        .copied()
        .ok_or_else(|| "invalid inline return".into())
}

struct Kernel<'a> {
    m: &'a Module,
    effects: &'a [&'a PointEffect],
    functions: Vec<FnId>,
    phases: Vec<Phase>,
    size: Val,
    last: Val,
    texture: Val,
    uniforms: Vec<Val>,
    straight: FnId,
    store: FnId,
    pair: Ty,
    rgba: Ty,
}
impl Kernel<'_> {
    fn pair(&self, b: &Builder, [x, y]: [i32; 2]) -> Val {
        b.compose(self.pair, vec![b.i(x), b.i(y)])
    }
    fn clamp(&self, b: &Builder, p: Val) -> Val {
        b.math(Math::Clamp, p, Some(b.splat(Bi, b.i(0))), Some(self.last))
    }
    fn round(&self, b: &Builder, color: Val) -> Val {
        b.call(self.store, vec![color])
    }
    // Each phase starts at a spatial effect (or the first effect). Its tail
    // consists of point operations which need no additional barriers.
    fn evaluate(
        &self,
        b: &Builder,
        phase: usize,
        pixel: Val,
        origin: Option<Val>,
        memo: &mut Vec<(E, Val)>,
    ) -> Result<Val, String> {
        let current = &self.phases[phase];
        let uv = b.binary(
            Bin::Divide,
            b.add(b.cast(pixel, ScalarKind::Float), b.splat(Bi, b.f(0.5))),
            self.size,
        );
        let mut sampled = Vec::new();
        for &offset in self.effects[current.first].offsets() {
            let site = if offset == [0, 0] {
                pixel
            } else {
                b.add(pixel, self.pair(b, offset))
            };
            let value = if phase == 0 {
                b.expr(E::ImageLoad {
                    image: self.texture,
                    coordinate: self.clamp(b, site),
                    array_index: None,
                    sample: None,
                    level: Some(b.i(0)),
                })
            } else if let Some(base) = origin {
                let prev = &self.phases[phase - 1];
                let xy = b.add(b.sub(site, base), self.pair(b, prev.pad.map(|n| n as i32)));
                let index = b.add(b.mul(b.at(xy, 1), b.i(prev.span[0] as i32)), b.at(xy, 0));
                b.load(b.index(b.global(prev.array.ok_or("missing shared image")?), index))
            } else {
                self.evaluate(b, phase - 1, self.clamp(b, site), None, memo)?
            };
            sampled.push(value);
        }
        let straight_tile =
            origin.is_some() && phase != 0 && self.effects[current.first].full_strength;
        let mut value = *sampled.first().ok_or("missing center")?;
        for index in current.first..current.first + current.count {
            let p = self.uniforms[index];
            let color = if index == current.first && straight_tile {
                value
            } else {
                b.call(self.straight, vec![value])
            };
            let mut args = vec![uv, color, b.swizzle(Tri, p), self.size];
            if index == current.first {
                for &v in sampled.iter().skip(1) {
                    args.push(if straight_tile {
                        v
                    } else {
                        b.call(self.straight, vec![v])
                    });
                }
            }
            let filtered = inline(self.m, b, self.functions[index], args, memo)?;
            let alpha = b.math(Math::Clamp, b.at(filtered, 3), Some(b.f(0.)), Some(b.f(1.)));
            let rgb = b.math(
                Math::Max,
                b.swizzle(Tri, filtered),
                Some(b.splat(Tri, b.f(0.))),
                None,
            );
            let output = b.compose(self.rgba, vec![b.mul(rgb, alpha), alpha]);
            let strength = b.at(p, 3);
            value = if self.effects[index].full_strength {
                output
            } else {
                b.expr(E::Select {
                    condition: b.binary(Bin::GreaterEqual, strength, b.f(1.)),
                    accept: output,
                    reject: b.math(Math::Mix, value, Some(output), Some(strength)),
                })
            };
            if index + 1 != self.effects.len() {
                value = self.round(b, value);
            }
        }
        Ok(value)
    }
}

pub fn compile_neighborhood(
    effects: &[&PointEffect],
    limit: TileLimit,
    path: NeighborhoodPath,
    metal: bool,
    dump: bool,
) -> Result<Neighborhood, String> {
    let compute = path == NeighborhoodPath::Compute;
    let (code, mut phases) = schedule(
        effects,
        if compute {
            limit
        } else {
            TileLimit {
                lanes: 128,
                bytes: u32::MAX,
            }
        },
        dump,
    )?;
    let mut visits = 1usize;
    let mut work = 0usize;
    for phase in phases.iter().rev() {
        work = work.saturating_add(phase.count.saturating_mul(visits));
        visits = visits.saturating_mul(effects[phase.first].offsets().len());
    }
    if !compute && (work > 64 || visits > 128) {
        return Err("excessive fragment recomputation".into());
    }
    let mut m = effects[0].module.clone();
    let rgba = ty(&mut m, vector(Quad));
    let pair = ty(
        &mut m,
        TypeInner::Vector {
            size: Bi,
            scalar: Scalar::I32,
        },
    );
    let uint3 = ty(
        &mut m,
        TypeInner::Vector {
            size: Tri,
            scalar: Scalar::U32,
        },
    );
    let int = ty(&mut m, TypeInner::Scalar(Scalar::I32));
    let functions = effects
        .iter()
        .enumerate()
        .map(|(i, e)| e.link(&mut m, i))
        .collect::<Result<Vec<_>, _>>()?;
    let (params, first) = stage_uniforms(&mut m, rgba, effects.len())?;
    let tex = m
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("xr_effect_color"))
        .map(|(h, _)| h)
        .ok_or("missing source")?;
    let frag = m
        .entry_points
        .iter()
        .position(|e| e.name == "xr_effect_fragment" && e.stage == ShaderStage::Fragment)
        .ok_or("missing fragment")?;
    let b = if compute {
        Builder::default()
    } else {
        let f = &m.entry_points[frag].function;
        Builder::new(Function {
            arguments: f.arguments.clone(),
            result: f.result.clone(),
            ..Default::default()
        })
    };
    let output = if compute {
        let image = ty(
            &mut m,
            TypeInner::Image {
                dim: naga::ImageDimension::D2,
                arrayed: false,
                class: ImageClass::Storage {
                    format: StorageFormat::Rgba16Float,
                    access: StorageAccess::STORE,
                },
            },
        );
        for (i, phase) in phases.iter_mut().rev().skip(1).enumerate() {
            let arr = ty(
                &mut m,
                TypeInner::Array {
                    base: rgba,
                    size: ArraySize::Constant(
                        NonZeroU32::new(phase.span[0] * phase.span[1]).ok_or("empty window")?,
                    ),
                    stride: 16,
                },
            );
            phase.array = Some(m.global_variables.append(
                GlobalVariable {
                    name: Some(format!("xrs_tile_{i}")),
                    ty: arr,
                    space: AddressSpace::WorkGroup,
                    binding: None,
                    init: None,
                    memory_decorations: Default::default(),
                },
                Span::UNDEFINED,
            ));
        }
        Some(m.global_variables.append(
            GlobalVariable {
                name: Some("xrs_output".into()),
                ty: image,
                space: AddressSpace::Handle,
                binding: Some(ResourceBinding {
                    group: 0,
                    binding: 3,
                }),
                init: None,
                memory_decorations: Default::default(),
            },
            Span::UNDEFINED,
        ))
    } else {
        None
    };
    let settings = b.global(params);
    let size = b.load(b.at(settings, 0));
    let extent = b.cast(size, ScalarKind::Sint);
    let store = store_function(&mut m, rgba, metal);
    let k = Kernel {
        m: &m,
        effects,
        functions,
        phases,
        size,
        last: b.sub(extent, b.splat(Bi, b.i(1))),
        texture: b.global(tex),
        uniforms: (0..effects.len())
            .map(|i| b.load(b.at(settings, first + i as u32)))
            .collect(),
        straight: helper(&m, "xr_effect_straight_color")?,
        store,
        pair,
        rgba,
    };
    let last = k.phases.len() - 1;
    let [gx, gy] = code.group;
    if let Some(output) = output {
        let global = b.arg(uint3, Some(BuiltIn::GlobalInvocationId));
        let local = b.arg(uint3, Some(BuiltIn::LocalInvocationId));
        let xy = |id| b.cast(b.swizzle(Bi, id), ScalarKind::Sint);
        let pixel = xy(global);
        let origin = b.sub(pixel, xy(local));
        let lane = b.add(
            b.at(xy(local), 0),
            b.mul(b.at(xy(local), 1), b.i(gx as i32)),
        );
        for (i, stage) in k.phases[..last].iter().enumerate() {
            let index = b.local(int);
            b.store(index, lane);
            let body = b.try_block(|| {
                let n = b.load(index);
                b.when(
                    b.binary(
                        Bin::GreaterEqual,
                        n,
                        b.i((stage.span[0] * stage.span[1]) as i32),
                    ),
                    || b.push(S::Break),
                );
                let pitch = b.i(stage.span[0] as i32);
                let delta = b.compose(
                    pair,
                    vec![
                        b.binary(Bin::Modulo, n, pitch),
                        b.binary(Bin::Divide, n, pitch),
                    ],
                );
                let at = k.clamp(
                    &b,
                    b.add(
                        origin,
                        b.sub(delta, k.pair(&b, stage.pad.map(|x| x as i32))),
                    ),
                );
                let color = k.evaluate(&b, i, at, Some(origin), &mut Vec::new())?;
                let stored = if k.effects[k.phases[i + 1].first].full_strength {
                    b.call(k.straight, vec![color])
                } else {
                    color
                };
                b.store(
                    b.index(b.global(stage.array.ok_or("missing window")?), n),
                    stored,
                );
                Ok(())
            })?;
            let continuing =
                b.block(|| b.store(index, b.add(b.load(index), b.i((gx * gy) as i32))));
            b.push(S::Loop {
                body,
                continuing,
                break_if: None,
            });
            b.push(S::ControlBarrier(naga::Barrier::WORK_GROUP));
        }
        let accept = b.try_block(|| {
            let color = k.evaluate(&b, last, pixel, Some(origin), &mut Vec::new())?;
            b.push(S::ImageStore {
                image: b.global(output),
                coordinate: pixel,
                array_index: None,
                value: color,
            });
            Ok(())
        })?;
        b.push(S::If {
            condition: b.all(b.binary(Bin::Less, pixel, extent)),
            accept,
            reject: Block::new(),
        });
        b.push(S::Return { value: None });
        m.entry_points.clear();
        super::super::entry(
            &mut m,
            "xrs_neighborhood",
            b.finish(),
            ShaderStage::Compute,
            [gx, gy, 1],
        );
    } else {
        let pixel = b.cast(
            b.swizzle(Bi, b.expr(E::FunctionArgument(0))),
            ScalarKind::Sint,
        );
        let color = k.evaluate(&b, last, pixel, None, &mut Vec::new())?;
        b.ret(color);
        m.entry_points[frag].function = b.finish();
    }
    let info = validate(&m)?;
    let mask = super::super::reflect(&m, &info, if compute { 0 } else { frag })?;
    if mask != if compute { 13 } else { 5 } {
        return Err(format!("invalid neighborhood resource mask {mask}"));
    }
    Ok(Neighborhood {
        module: m,
        group: code.group,
        shared_bytes: if compute { code.shared_bytes } else { 0 },
        barriers: if compute { last } else { 0 },
        replay_work: work,
        before: code.before,
        after: code.after,
    })
}
