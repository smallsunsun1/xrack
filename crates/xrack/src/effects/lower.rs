use super::fx;
use fx::{Compiled, Operand, Operation as Op, V4};

fn cast(ty: fx::FieldType, v: &str) -> String {
    use fx::FieldType::*;
    match ty {
        Scalar => format!("vec4f(({v}).x)"),
        Integer => format!("vec4f(trunc(({v}).x))"),
        Flag => format!("vec4f(select(0.,1.,({v}).x>0.))"),
        Point => format!("vec4f(({v}).xyz,1.)"),
        Direction => format!("vec4f(({v}).xyz,0.)"),
        Color | Vector => format!("({v})"),
    }
}
fn formula(def: &fx::Formula, args: &[Operand], i: usize, body: &mut String) -> String {
    use fx::Math::*;
    for (k, eq) in def.ops.iter().enumerate() {
        let names = eq.args.map(|v| format!("calc{i}_{v}"));
        let [x, y, z, _] = &names;
        let value = match eq.op {
            Arg(n) => cast(def.inputs[n], &expression(args[n])),
            Number(n) => literal([n; 4]),
            Pack(indices) => {
                let expr = (0..4)
                    .map(|k| format!("{}.{}", names[k], char::from(b"xyzw"[indices[k] as usize])))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("vec4f({expr})")
            }
            Swizzle(pattern) => format!(
                "{x}.{}",
                pattern
                    .map(|n| char::from(b"xyzw"[n as usize]))
                    .iter()
                    .collect::<String>()
            ),
            Inner(n) => {
                let s = &"xyzw"[..n as usize];
                format!("vec4f(dot({x}.{s},{y}.{s}))")
            }
            Magnitude(n) => format!("vec4f(length({x}.{}))", &"xyzw"[..n as usize]),
            Direction(n) => {
                let v = &"xyzw"[..n as usize];
                format!("select(vec4f(0.),{x}/max(length({x}.{v}),1e-7),length({x}.{v})>=1e-7)")
            }
            Less | LessEqual | GreaterEqual | Equal | NotEqual => {
                let test = match eq.op {
                    Less => "<",
                    LessEqual => "<=",
                    GreaterEqual => ">=",
                    Equal => "==",
                    _ => "!=",
                };
                format!("select(vec4f(0.),vec4f(1.),{x}{test}{y})")
            }
            Clamp => format!("min(max({x},{y}),{z})"),
            Smooth => {
                let t = format!("saturate(({z}-{x})/max({y}-{x},vec4f(1e-7)))");
                format!("({t}*{t}*(vec4f(3.)-2.*{t}))")
            }
            Ceil => format!("ceil({x})"),
            Round => format!("round({x})"),
            Sign => format!("sign({x})"),
            InverseSqrt => format!("inverseSqrt(max({x},vec4f(1e-7)))"),
            Fma => format!("fma({x},{y},{z})"),
            Power => format!("pow(max({x},vec4f(0.)),{y})"),

            Add => format!("{x}+{y}"),
            Sub => format!("{x}-{y}"),
            Mul => format!("{x}*{y}"),
            Div => format!(
                "select(vec4f(0.),{x}/select({y},vec4f(1.),abs({y})<vec4f(1e-7)),abs({y})>=vec4f(1e-7))"
            ),
            Min => format!("min({x},{y})"),
            Max => format!("max({x},{y})"),
            Neg => format!("-{x}"),
            Abs => format!("abs({x})"),
            Sin => format!("sin({x})"),
            Cos => format!("cos({x})"),
            Floor => format!("floor({x})"),
            Fract => format!("fract({x})"),
            Sqrt => format!("sqrt(max(vec4f(0.),{x}))"),
            Sat => format!("saturate({x})"),
            Dot => format!("vec4f(dot({x}.xyz,{y}.xyz))"),
            Cross => format!("vec4f(cross({x}.xyz,{y}.xyz),0.)"),
            Unit => format!("vec4f(safe_unit({x}.xyz),{x}.w)"),
            Mix => format!("mix({x},{y},{z})"),
            Step => format!("step({x},{y})"),
            Greater => format!("select(vec4f(0.),vec4f(1.),{x}>{y})"),
            Select => format!("select({z},{y},{x}>vec4f(0.))"),
            Length => format!("vec4f(length({x}.xyz))"),
            Exp => format!("exp(clamp({x},vec4f(-15.),vec4f(15.)))"),
            Square => format!("{x}*{x}"),
        };

        let value = match eq.lanes {
            1 => format!("vec4f(({value}).x)"),
            2 => format!("vec4f(({value}).xy,0.,0.)"),
            3 => format!("vec4f(({value}).xyz,0.)"),
            _ => value,
        };
        body.push_str(&format!("let calc{i}_{k}={value}; if !all(abs(calc{i}_{k})<=vec4f(1e7)){{(*p).status=vec4u(0u);return true;}}\n"));
    }
    cast(def.output, &format!("calc{i}_{}", def.ops.len() - 1))
}
fn literal(v: V4) -> String {
    format!("vec4f({:?},{:?},{:?},{:?})", v[0], v[1], v[2], v[3])
}
fn expression(v: Operand) -> String {
    match v {
        Operand::Constant(x) => literal(x),
        Operand::Temp(i) => format!("t{i}"),
        Operand::Uniform(i) => format!("frame.user[{i}]"),
        Operand::Random(n) => format!("random4(seed ^ {n}u)"),
        Operand::Time => "timer".to_owned(),
        Operand::Lane(i) => format!("(*p).data[{i}]"),
    }
}
// Operations are typed data, never user-provided shader text. The shader
// contains only closed opcodes, verified indices and finite numeric literals.
pub fn shader(program: &Compiled) -> Result<String, String> {
    let mut body = String::from(
        r#"
fn execute(p:ptr<function,Particle>,stage:u32)->bool{
    let timer=vec4f(clamp((*p).data[0].w/max(1e-6,(*p).data[1].w),0.,1.),
                    (*p).data[0].w,frame.clock.x,frame.clock.y);
    let seed=(*p).tag.y^config.header.y^((*p).tag.x*0x85ebca6bu);
    var kill=false;
    switch ((*p).tag.x*4u+stage) {
"#,
    );
    for (e, emitter) in program.emitters.iter().enumerate() {
        for (k, plan) in emitter.stages.iter().enumerate() {
            if plan.operations.is_empty() {
                continue;
            }
            body.push_str(&format!("case {}u: {{\n", e * 4 + k));
            for (i, node) in plan.operations.iter().enumerate() {
                let [a, b, c] = node.input.map(expression);
                let reference = format!("t{i}");
                let expr = match &node.op {
                    Op::Kernel { .. } => formula(
                        &program.kernels[node.address],
                        &node.kernel_args,
                        i,
                        &mut body,
                    ),
                    Op::Lookup(_) => format!("read_table({}u,{a})", node.address),
                    Op::Pass | Op::Store(_) | Op::Kill | Op::Signal(_) => a,
                    Op::Add => format!("{a}+{b}"),
                    Op::Subtract => format!("{a}-{b}"),
                    Op::Multiply => format!("{a}*{b}"),
                    Op::Min => format!("min({a},{b})"),
                    Op::Max => format!("max({a},{b})"),
                    Op::Dot => format!("vec4f(dot({a}.xyz,{b}.xyz))"),
                    Op::Cross => format!("vec4f(cross({a}.xyz,{b}.xyz),0.)"),
                    Op::Abs => format!("abs({a})"),
                    Op::Sin => format!("sin({a})"),
                    Op::Cos => format!("cos({a})"),
                    Op::Saturate => format!("saturate({a})"),
                    Op::Normalize => format!("vec4f(safe_unit({a}.xyz),{a}.w)"),
                    Op::Mix => format!("{a}+({b}-{a})*{c}"),
                    Op::Greater => format!("select(vec4f(0.),vec4f(1.),{a}>{b})"),
                    Op::Select => format!("select({c},{b},{a}>vec4f(0.))"),
                    Op::Swizzle(order) => {
                        let letters: String = order
                            .iter()
                            .map(|&n| char::from(b"xyzw"[n as usize]))
                            .collect();
                        format!("{a}.{letters}")
                    }
                    Op::Field(_) => format!("vector_at({}u,{a}.xyz)", node.address),
                    Op::Curl => format!("spin({a})"),
                    Op::Curve(keys) => {
                        body.push_str(&format!("var spline{i}={};\n", literal(keys[0].value)));
                        for pair in keys.windows(2) {
                            let (x, y) = (pair[0], pair[1]);
                            let [base, slope, quadratic, cubic] = x.coefficients(y).map(literal);
                            if x.hold {
                                body.push_str(&format!(
                                    "if {a}.x>={:?}{{spline{i}={base};}}\n",
                                    x.time
                                ));
                            } else {
                                body.push_str(&format!("if {a}.x>={:?} {{let t=saturate(({a}.x-({:?}))/({:?}));spline{i}={base}+t*({slope}+t*({quadratic}+t*{cubic}));}}\n",x.time,x.time,y.time-x.time));
                            }
                            body.push_str(&format!(
                                "if {a}.x>={:?}{{spline{i}={};}}\n",
                                y.time,
                                literal(y.value)
                            ));
                        }
                        format!("spline{i}")
                    }
                    Op::Call { .. } | Op::Include(_) => {
                        return Err("Effect graph has not been inlined".into());
                    }
                };
                body.push_str(&format!("let {reference}={expr};\nif !all(abs({reference})<=vec4f(1e7)) {{ (*p).status=vec4u(0u); return true; }}\n"));
                match &node.op {
                    Op::Store(_) => {
                        body.push_str(&format!("(*p).data[{}]={reference};\n", node.address))
                    }
                    Op::Signal(_) => {
                        let bit = node.address;
                        body.push_str(&format!("if {reference}.x>0.{{if (((*p).status.z&{bit}u)==0u){{(*p).status.y|={bit}u;}}(*p).status.z|={bit}u;}}else{{(*p).status.z&=~{bit}u;}}\n"));
                    }
                    Op::Kill => body.push_str(&format!("kill=kill||{reference}.x>0.;\n")),
                    _ => {}
                }
                if body.len() > 2 * 1024 * 1024 {
                    return Err("Generated effect kernel exceeds 2 MiB".into());
                }
            }
            body.push_str("}\n");
        }
    }
    body.push_str("default:{} } return kill; }\n");
    body.push_str("fn filter_payloads(p:ptr<function,Particle>){\n");
    for (channel, schema) in &program.payloads {
        let bit = program
            .signal(&fx::Signal::Channel(channel.clone()))
            .ok_or("Unknown payload channel")?;
        let mut checks = Vec::new();
        for (field, kind) in schema {
            let id = program.attribute(field).ok_or("Unknown payload field")?;
            let x = format!("(*p).data[{id}].x");
            match kind {
                fx::FieldType::Integer => checks.push(format!("floor({x})!={x}")),
                fx::FieldType::Flag => checks.push(format!("({x}!=0.&&{x}!=1.)")),
                _ => {}
            }
        }
        if !checks.is_empty() {
            let invalid = checks.join("||");
            body.push_str(&format!("if (((*p).status.y&{bit}u)!=0u)&&({invalid}){{(*p).status.y&=~{bit}u;atomicAdd(&channels.counters[7],1u);}}\n"));
        }
    }
    body.push_str("}\n");
    Ok(include_str!("simulation.wgsl").replace("// XRACK_EFFECT_GRAPH", &body))
}

pub(super) fn constants(
    program: &Compiled,
    colliders: &fx::Scene,
    fields: &[(String, fx::VectorField)],
) -> Result<(Vec<u32>, Vec<u32>), String> {
    let mut config = vec![
        program.emitters.len() as u32,
        program.seed,
        colliders.shapes.len() as u32,
        fields.len() as u32,
    ];
    let mut links = vec![];
    for e in &program.emitters {
        let l = &e.layer;
        config.extend([e.start, e.count, e.trail_base as u32, e.trail_count as u32]);
        let row = |v: fx::V3, w: f32| [v[0], v[1], v[2], w];
        let c = l.collision.map_or([0.; 4], |c| {
            [
                c.radius,
                c.restitution,
                c.friction,
                if c.kill { 1. } else { 0. },
            ]
        });
        for a in [
            row(l.position, l.size),
            l.color,
            row(l.velocity, l.lifetime),
            row(l.spread, 0.),
            row(l.gravity, 0.),
            c,
        ] {
            config.extend(a.map(f32::to_bits));
        }
        config.extend([
            (links.len() / 8) as u32,
            e.links.len() as u32,
            l.collision.map_or(0, |c| c.bounces),
            0,
        ]);
        for r in &e.links {
            links.extend([r.from.unwrap_or(u32::MAX), r.mask, r.count, r.inherit]);
            links.extend(
                [r.velocity, r.normal_speed, if r.tint { 1. } else { 0. }, 0.].map(f32::to_bits),
            );
        }
    }
    config.resize(4 + 128 * 32, 0);
    if links.is_empty() {
        links.resize(8, 0);
    }
    config.extend(links);
    let stripe = colliders.shapes.len() + fields.len();
    let n = stripe + program.tables.len();
    let mut tables = vec![0u32; (n * 16).max(4)];
    for (i, shape) in colliders.shapes.iter().enumerate() {
        let base = i * 16;
        use fx::Collider::*;
        let (kind, a, r, b) = match shape {
            Plane { normal, offset } => (0, *normal, *offset, [0.; 3]),
            Sphere { center, radius } => (1, *center, *radius, [0.; 3]),
            Box { center, extent } => (2, *center, 0., *extent),
            Capsule { from, to, radius } => (3, *from, *radius, *to),
            OrientedBox {
                center,
                axes,
                extent,
            } => {
                for i in 0..3 {
                    let k = base + i * 4;
                    let values = if i == 0 { *center } else { axes[i - 1] };
                    tables[k..k + 3].copy_from_slice(&values.map(f32::to_bits));
                    tables[k + 3] = extent[i].to_bits();
                }
                tables[base + 12] = 6;
                tables[base + 13..base + 16].copy_from_slice(&axes[2].map(f32::to_bits));
                continue;
            }
            Distance(field) => {
                grid(&mut tables, base, &field.grid, 4)?;
                tables.extend(field.distance.iter().map(|f| f.to_bits()));
                continue;
            }
        };
        tables[base..base + 3].copy_from_slice(&a.map(f32::to_bits));
        tables[base + 3] = r.to_bits();
        tables[base + 4..base + 7].copy_from_slice(&b.map(f32::to_bits));
        tables[base + 12] = kind;
    }
    for (i, (_, f)) in fields.iter().enumerate() {
        grid(&mut tables, (i + colliders.shapes.len()) * 16, &f.grid, 5)?;
        tables.extend(f.data.iter().flatten().map(|v| v.to_bits()));
    }
    for (i, t) in program.tables.iter().enumerate() {
        let start = (stripe + i) * 16;
        tables[start..start + 3].copy_from_slice(&t.layout());
        if let fx::Table::Data(grid) = t {
            tables[start + 4] = grid.size[2];
        }
        tables[start + 3] = u32::try_from(tables.len()).map_err(|e| e.to_string())?;
        tables.extend(t.values().iter().flatten().map(|v| v.to_bits()));
    }
    Ok((config, tables))
}
fn grid(data: &mut [u32], base: usize, g: &fx::Grid, kind: u32) -> Result<(), String> {
    let offset = u32::try_from(data.len()).map_err(|e| e.to_string())?;
    data[base..base + 3].copy_from_slice(&g.origin.map(f32::to_bits));
    data[base + 4..base + 7].copy_from_slice(&g.step.map(f32::to_bits));
    data[base + 8..base + 11].copy_from_slice(&g.size);
    data[base + 11] = offset;
    data[base + 12] = kind;
    Ok(())
}
