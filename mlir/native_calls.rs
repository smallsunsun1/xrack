//! Generate the type sequence checked by the native-call verifier.
use xrack_syntax::{ast::Type, native::NativeOp};

fn code(ty: Option<&Type>) -> char {
    match ty {
        None => 'r',
        Some(Type::Int) => 'i',
        Some(Type::Float) => 'f',
        Some(Type::Bool) => 'b',
        Some(Type::String) => 's',
        Some(Type::Length) => 'l',
        Some(Type::Point2D) => 'p',
        Some(Type::Point3D) => 'P',
        Some(Type::Vector2D) => 'v',
        Some(Type::Vector3D) => 'V',
        Some(Type::Quaternion3D) => 'q',
        Some(Type::Color) => 'c',
        Some(Type::PhysicsContact3D) => 'C',
        Some(Type::PhysicsWorld3D) => 'W',
        Some(Type::IntList) => 'I',
        Some(Type::StringList) => 'S',
        Some(other) => panic!("native type not supported in MLIR: {other:?}"),
    }
}
fn main() {
    for &op in NativeOp::ALL {
        let sig = op.signature();
        let arguments: String = sig
            .declaration
            .parameters
            .iter()
            .map(|p| code(p.expected))
            .collect();
        println!(
            "  {{\"{}\", \"{}\", '{}'}},",
            op.name(),
            arguments,
            code(sig.result)
        );
    }
}
