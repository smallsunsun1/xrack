//! Public signatures, with declaration order preserved across function families.
use super::*;

mod geometry;
mod physics;
mod standard;

#[derive(Clone, Copy)]
pub struct Parameter {
    pub label: &'static str,
    pub expected: Option<&'static crate::ast::Type>,
    optional: bool,
}

impl Parameter {
    pub const fn new(label: &'static str) -> Self {
        Self {
            label,
            expected: None,
            optional: false,
        }
    }

    pub const fn with_type(label: &'static str, ty: &'static crate::ast::Type) -> Self {
        Self {
            label,
            expected: Some(ty),
            optional: false,
        }
    }

    pub const fn optional(label: &'static str, ty: &'static crate::ast::Type) -> Self {
        Self {
            optional: true,
            ..Self::with_type(label, ty)
        }
    }
}

#[derive(Clone, Copy)]
pub struct Function {
    pub namespace: &'static str,
    pub member: &'static str,
    pub kind: FunctionKind,
    pub parameters: &'static [Parameter],
    pub result: Option<&'static str>,
    pub documentation: &'static str,
}

impl Function {
    pub fn minimum_arguments(&self) -> usize {
        self.parameters
            .iter()
            .take_while(|arg| !arg.optional)
            .count()
    }

    pub fn signature(&self) -> String {
        let mut signature = format!(
            "{}.{}({})",
            self.namespace,
            self.member,
            self.parameters
                .iter()
                .map(|parameter| parameter.label)
                .collect::<Vec<_>>()
                .join(", ")
        );
        if let Some(result) = self.result {
            signature.push_str(" -> ");
            signature.push_str(result);
        }
        signature
    }
}

const PHYSICS_WORLD: Parameter =
    Parameter::with_type("world: physicsworld3d", &Type::PhysicsWorld3D);

const XYZ: &[Parameter] = &[
    Parameter::with_type("x: float", &Type::Float),
    Parameter::with_type("y: float", &Type::Float),
    Parameter::with_type("z: float", &Type::Float),
];

// Keep the public catalog contiguous and const for callers that traverse
// all operations. Native declarations follow the standard functions.
pub const FUNCTIONS: &[Function] = &{
    let mut all = [physics::TABLE[0];
        physics::TABLE.len()
            + geometry::TABLE.len()
            + standard::TABLE.len()
            + crate::native::CATALOG.len()];
    let families = [physics::TABLE, geometry::TABLE, standard::TABLE];
    let mut next = 0;
    let mut family = 0;
    while family < families.len() {
        let functions = families[family];
        let mut i = 0;
        while i < functions.len() {
            all[next] = functions[i];
            next += 1;
            i += 1;
        }
        family += 1;
    }
    let mut i = 0;
    while i < crate::native::CATALOG.len() {
        all[next + i] = crate::native::CATALOG[i].declaration;
        i += 1;
    }
    all
};

pub fn function(namespace: &str, member: &str) -> Option<&'static Function> {
    FUNCTIONS
        .iter()
        .find(|function| function.namespace == namespace && function.member == member)
}

pub struct Constant {
    pub namespace: &'static str,
    pub member: &'static str,
    pub value: f64,
    pub documentation: &'static str,
}

pub const CONSTANTS: &[Constant] = &[
    Constant {
        namespace: "Math",
        member: "pi",
        value: std::f64::consts::PI,
        documentation: "The ratio of a circle's circumference to its diameter.",
    },
    Constant {
        namespace: "Math",
        member: "tau",
        value: std::f64::consts::TAU,
        documentation: "The number of radians in a full turn.",
    },
    Constant {
        namespace: "Math",
        member: "e",
        value: std::f64::consts::E,
        documentation: "The base of the natural logarithm.",
    },
];

pub fn constant(namespace: &str, member: &str) -> Option<&'static Constant> {
    CONSTANTS
        .iter()
        .find(|constant| constant.namespace == namespace && constant.member == member)
}
