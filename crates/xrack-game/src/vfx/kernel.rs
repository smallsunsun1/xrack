//! Pure arithmetic and WGSL kernels share one checked instruction sequence
//! and the same numeric rules on host and device.
use super::*;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kernel {
    pub inputs: Vec<FieldType>,
    pub output: FieldType,
    pub expression: KernelSource,
}

/// Text is parsed on import. Only validated math reaches a device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum KernelSource {
    Formula(String),
    Wgsl { wgsl: String },
}
impl From<&str> for KernelSource {
    fn from(s: &str) -> Self {
        Self::Formula(s.to_owned())
    }
}
impl From<String> for KernelSource {
    fn from(s: String) -> Self {
        Self::Formula(s)
    }
}
impl std::fmt::Display for KernelSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Formula(v) | Self::Wgsl { wgsl: v } => f.write_str(v),
        }
    }
}
pub const MAX_EQUATIONS: usize = 192;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Math {
    Pack([u8; 4]),
    Swizzle([u8; 4]),
    Inner(u8),
    Magnitude(u8),
    Direction(u8),
    Less,
    LessEqual,
    GreaterEqual,
    Equal,
    NotEqual,
    Clamp,
    Smooth,
    Ceil,
    Round,
    Sign,
    InverseSqrt,
    Fma,
    Power,

    Arg(usize),
    Number(f32),
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    Neg,
    Abs,
    Sin,
    Cos,
    Floor,
    Fract,
    Sqrt,
    Sat,
    Dot,
    Cross,
    Unit,
    Mix,
    Step,
    Greater,
    Select,
    Length,
    Exp,
    Square,
}
#[derive(Clone, Copy, Debug)]
pub struct Equation {
    pub op: Math,
    pub args: [usize; 4],
    pub lanes: u8,
}
#[derive(Clone, Debug)]
pub struct Formula {
    pub inputs: Vec<FieldType>,
    pub output: FieldType,
    pub ops: Vec<Equation>,
}
impl Kernel {
    pub fn compile(&self) -> Result<Formula, String> {
        if let KernelSource::Wgsl { wgsl } = &self.expression {
            let compiled = wgsl::compile(wgsl)?;
            check(
                self.inputs == compiled.inputs && self.output == compiled.output,
                "WGSL function and declared pin types disagree",
            )?;
            return Ok(compiled);
        }
        let KernelSource::Formula(text) = &self.expression else {
            return Err("Invalid formula".into());
        };
        check(
            self.inputs.len() <= MAX_ARGUMENTS && text.len() <= 8192,
            "Invalid kernel signature",
        )?;
        let mut ops = Vec::new();
        let mut stack = Vec::new();
        for token in text.split_whitespace() {
            use Math::*;
            let op = match token {
                "a" => Arg(0),
                "b" => Arg(1),
                "c" => Arg(2),
                s if s.len() == 1 && (b'd'..=b'p').contains(&s.as_bytes()[0]) => {
                    Arg((s.as_bytes()[0] - b'a') as usize)
                }
                "+" => Add,
                "-" => Sub,
                "*" => Mul,
                "/" => Div,
                "min" => Min,
                "max" => Max,
                "neg" => Neg,
                "abs" => Abs,
                "sin" => Sin,
                "cos" => Cos,
                "floor" => Floor,
                "fract" => Fract,
                "sqrt" => Sqrt,
                "sat" => Sat,
                "dot" => Dot,
                "cross" => Cross,
                "unit" => Unit,
                "mix" => Mix,
                "step" => Step,
                ">" => Greater,
                "select" => Select,
                "length" => Length,
                "exp" => Exp,
                "square" => Square,
                _ => Number(
                    token
                        .parse::<f32>()
                        .ok()
                        .filter(|v| finite(*v))
                        .ok_or_else(|| format!("Unknown formula term '{token}'"))?,
                ),
            };
            let count = match op {
                Arg(i) => {
                    check(i < self.inputs.len(), "Kernel argument outside signature")?;
                    0
                }
                Number(_) => 0,
                Mix | Select => 3,
                Add | Sub | Mul | Div | Min | Max | Greater | Cross | Dot | Step => 2,
                _ => 1,
            };
            check(
                ops.len() < MAX_EQUATIONS && stack.len() >= count,
                "Formula stack underflow or instruction limit",
            )?;
            let mut args = [0; 4];
            let split = stack.len() - count;
            args[..count].copy_from_slice(&stack[split..]);
            stack.truncate(split);
            stack.push(ops.len());
            ops.push(Equation { op, args, lanes: 4 });
        }
        check(stack.len() == 1, "A formula needs exactly one result")?;
        Ok(Formula {
            inputs: self.inputs.clone(),
            output: self.output,
            ops,
        })
    }
}
impl FieldType {
    pub fn cast(self, v: V4) -> V4 {
        match self {
            Self::Scalar => [v[0]; 4],
            Self::Integer => [v[0].trunc(); 4],
            Self::Flag => [if v[0] > 0. { 1. } else { 0. }; 4],
            Self::Point => v4(xyz(v), 1.),
            Self::Direction => v4(xyz(v), 0.),
            _ => v,
        }
    }
}
impl Formula {
    pub fn evaluate(&self, inputs: impl AsRef<[V4]>) -> V4 {
        let inputs = inputs.as_ref();
        if inputs.len() < self.inputs.len() {
            return [f32::INFINITY; 4];
        }
        self.compute(|i| inputs[i])
    }
    pub(super) fn compute(&self, mut input: impl FnMut(usize) -> V4) -> V4 {
        let mut values = [[0.; 4]; MAX_EQUATIONS];
        for (i, step) in self.ops.iter().enumerate() {
            use Math::*;
            let [a, b, c, _] = step.args.map(|v| values[v]);
            values[i] = match step.op {
                Arg(n) => self.inputs[n].cast(input(n)),
                Number(n) => [n; 4],
                Pack(indices) => std::array::from_fn(|k| values[step.args[k]][indices[k] as usize]),
                Swizzle(indices) => indices.map(|k| a[k as usize]),
                Inner(n) => [a.iter().zip(b).take(n as usize).map(|(x, y)| x * y).sum(); 4],
                Magnitude(n) => [a.iter().take(n as usize).map(|x| x * x).sum::<f32>().sqrt(); 4],
                Direction(n) => {
                    let length = a.iter().take(n as usize).map(|x| x * x).sum::<f32>().sqrt();
                    if length < 1e-7 {
                        [0.; 4]
                    } else {
                        a.map(|v| v / length)
                    }
                }

                Dot => [dot(xyz(a), xyz(b)); 4],
                Cross => v4(cross(xyz(a), xyz(b)), 0.),
                Length => [dot(xyz(a), xyz(a)).sqrt(); 4],
                Unit => v4(unit(xyz(a)), a[3]),
                op => std::array::from_fn(|k| {
                    let (x, y, z) = (a[k], b[k], c[k]);
                    match op {
                        Add => x + y,
                        Less => f32::from(x < y),
                        LessEqual => f32::from(x <= y),
                        GreaterEqual => f32::from(x >= y),
                        Equal => f32::from(x == y),
                        NotEqual => f32::from(x != y),
                        Clamp => x.max(y).min(z),
                        Smooth => {
                            let v = ((z - x) / (y - x).max(1e-7)).clamp(0., 1.);
                            v * v * (3. - 2. * v)
                        }
                        Ceil => x.ceil(),
                        Round => x.round_ties_even(),
                        Sign => {
                            if x == 0. {
                                0.
                            } else {
                                x.signum()
                            }
                        }
                        InverseSqrt => 1. / x.max(1e-7).sqrt(),
                        Fma => x.mul_add(y, z),
                        Power => x.max(0.).powf(y),

                        Sub => x - y,
                        Mul => x * y,
                        Div => {
                            if y.abs() < 1e-7 {
                                0.
                            } else {
                                x / y
                            }
                        }
                        Min => x.min(y),
                        Max => x.max(y),
                        Neg => -x,
                        Abs => x.abs(),
                        Sin => x.sin(),
                        Cos => x.cos(),
                        Floor => x.floor(),
                        Fract => x - x.floor(),
                        Sqrt => x.max(0.).sqrt(),
                        Sat => x.clamp(0., 1.),
                        Mix => x + (y - x) * z,
                        Step => {
                            if y >= x {
                                1.
                            } else {
                                0.
                            }
                        }
                        Greater => {
                            if x > y {
                                1.
                            } else {
                                0.
                            }
                        }
                        Select => {
                            if x > 0. {
                                y
                            } else {
                                z
                            }
                        }
                        Exp => x.clamp(-15., 15.).exp(),
                        Square => x * x,
                        _ => 0.,
                    }
                }),
            };
            if step.lanes == 1 {
                values[i] = [values[i][0]; 4];
            } else {
                values[i][step.lanes as usize..].fill(0.);
            }
            if !values[i].iter().all(|v| finite(*v)) {
                return [f32::INFINITY; 4];
            }
        }
        self.output.cast(values[self.ops.len() - 1])
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Table {
    Data(DataGrid),
    Matrix([V4; 4]),
    Texture { size: [u32; 2], pixels: Vec<V4> },
    Buffer(Vec<V4>),
}
impl Table {
    pub fn values(&self) -> &[V4] {
        match self {
            Self::Matrix(m) => m,
            Self::Data(g) => &g.values,
            Self::Texture { pixels, .. } => pixels,
            Self::Buffer(b) => b,
        }
    }
    pub fn layout(&self) -> [u32; 3] {
        match self {
            Self::Matrix(_) => [0, 4, 1],
            Self::Data(g) => [
                match g.sampling {
                    Sampling::Index => 3,
                    Sampling::Nearest => 4,
                    Sampling::Linear => 5,
                },
                g.size[0],
                g.size[1],
            ],
            Self::Texture { size: [w, h], .. } => [1, *w, *h],
            Self::Buffer(b) => [2, b.len() as u32, 1],
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if let Self::Data(grid) = self {
            return grid.validate();
        }
        let [_, w, h] = self.layout();
        check(
            w > 0
                && h > 0
                && w.checked_mul(h) == Some(self.values().len() as u32)
                && self.values().len() <= 1_048_576
                && self.values().iter().flatten().copied().all(finite),
            "Invalid data table",
        )
    }
    pub fn sample(&self, v: V4) -> V4 {
        match self {
            Self::Data(grid) => grid.sample(v),
            Self::Matrix(m) => m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3] * v[3]),
            Self::Texture {
                size: [w, h],
                pixels,
            } => {
                let cell =
                    |x: f32, n: u32| ((x.clamp(0., 1.) * n as f32) as u32).min(n.saturating_sub(1));
                let i = u64::from(cell(v[1], *h)) * u64::from(*w) + u64::from(cell(v[0], *w));
                pixels.get(i as usize).copied().unwrap_or_default()
            }
            Self::Buffer(b) => b
                .get((v[0] as usize).min(b.len().saturating_sub(1)))
                .copied()
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulationPass {
    pub name: String,
    pub after: Stage,
    pub dependencies: Vec<String>,
    pub group: String,
    pub iterations: u8,
}
impl Layer {
    pub(crate) fn schedule(&self, when: Stage) -> Result<Vec<&SimulationPass>, String> {
        let mut done = std::collections::BTreeSet::new();
        let mut steps = vec![];
        let mut names = std::collections::BTreeSet::new();
        check(
            self.passes.len() <= 32
                && self.passes.iter().all(|v| {
                    !v.name.is_empty()
                        && v.name.len() <= 80
                        && names.insert(&v.name)
                        && (1..=16).contains(&v.iterations)
                        && v.dependencies.len() <= 32
                }),
            "Invalid pass name, count or iterations",
        )?;
        let count = self.passes.iter().filter(|s| s.after == when).count();
        while steps.len() < count {
            let next = self
                .passes
                .iter()
                .find(|p| {
                    p.after == when
                        && !done.contains(&p.name)
                        && p.dependencies.iter().all(|k| done.contains(k))
                })
                .ok_or("Circular, missing or cross-stage pass dependency")?;
            done.insert(&next.name);
            steps.push(next);
        }
        Ok(steps)
    }
}
