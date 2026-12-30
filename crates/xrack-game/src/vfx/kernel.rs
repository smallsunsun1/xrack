//! Numeric extensions use a bounded, side-effect-free stack language. Each
//! symbol maps to an instruction with both a reference and a device evaluator.
//! No text from an asset is interpolated into the shader.
use super::*;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kernel {
    pub inputs: Vec<FieldType>,
    pub output: FieldType,
    pub expression: String,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Math {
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
    pub args: [usize; 3],
}
#[derive(Clone, Debug)]
pub struct Formula {
    pub inputs: Vec<FieldType>,
    pub output: FieldType,
    pub ops: Vec<Equation>,
}
impl Kernel {
    pub fn compile(&self) -> Result<Formula, String> {
        check(
            self.inputs.len() <= 3 && self.expression.len() <= 2048,
            "Invalid kernel signature",
        )?;
        let mut ops = Vec::new();
        let mut stack = Vec::new();
        for token in self.expression.split_whitespace() {
            use Math::*;
            let op = match token {
                "a" => Arg(0),
                "b" => Arg(1),
                "c" => Arg(2),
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
                ops.len() < 64 && stack.len() >= count,
                "Formula stack underflow or instruction limit",
            )?;
            let mut args = [0; 3];
            let split = stack.len() - count;
            args[..count].copy_from_slice(&stack[split..]);
            stack.truncate(split);
            stack.push(ops.len());
            ops.push(Equation { op, args });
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
    pub fn evaluate(&self, inputs: [V4; 3]) -> V4 {
        let mut values = [[0.; 4]; 64];
        for (i, step) in self.ops.iter().enumerate() {
            use Math::*;
            let [a, b, c] = step.args.map(|v| values[v]);
            values[i] = match step.op {
                Arg(n) => self.inputs[n].cast(inputs[n]),
                Number(n) => [n; 4],
                Dot => [dot(xyz(a), xyz(b)); 4],
                Cross => v4(cross(xyz(a), xyz(b)), 0.),
                Length => [dot(xyz(a), xyz(a)).sqrt(); 4],
                Unit => v4(unit(xyz(a)), a[3]),
                op => std::array::from_fn(|k| {
                    let (x, y, z) = (a[k], b[k], c[k]);
                    match op {
                        Add => x + y,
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
            if !values[i].iter().all(|v| finite(*v)) {
                return [f32::INFINITY; 4];
            }
        }
        self.output.cast(values[self.ops.len() - 1])
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Table {
    Matrix([V4; 4]),
    Texture { size: [u32; 2], pixels: Vec<V4> },
    Buffer(Vec<V4>),
}
impl Table {
    pub fn values(&self) -> &[V4] {
        match self {
            Self::Matrix(m) => m,
            Self::Texture { pixels, .. } => pixels,
            Self::Buffer(b) => b,
        }
    }
    pub fn layout(&self) -> [u32; 3] {
        match self {
            Self::Matrix(_) => [0, 4, 1],
            Self::Texture { size: [w, h], .. } => [1, *w, *h],
            Self::Buffer(b) => [2, b.len() as u32, 1],
        }
    }
    pub fn validate(&self) -> Result<(), String> {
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
