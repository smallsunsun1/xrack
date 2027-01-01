//! Check bindings at the public API boundary, before writing any output.
//! Private declarations are deliberately absent from HostSchema.
use super::{CallableKind, Capability, HostSchema, HostTarget, PORTABLE_SCALARS};
use xrack_syntax::ast::Type;

/// An XR value shared by the C ABI and every typed SDK.
pub struct HostScalar {
    pub ty: Type,
    pub name: &'static str,
    pub list: Option<Type>,
    pub c_kind: i32,
    pub typescript: &'static str,
    pub swift: &'static str,
    pub kotlin: &'static str,
}

impl HostScalar {
    pub fn get(ty: &Type) -> Option<&'static Self> {
        PORTABLE_SCALARS.iter().find(|scalar| scalar.ty == *ty)
    }
}

impl HostTarget {
    fn require(self, capability: Capability, path: &str) -> Result<(), String> {
        if self.supports(capability) {
            Ok(())
        } else {
            Err(format!(
                "{path}: {} bindings do not support {capability:?}",
                self.name()
            ))
        }
    }

    fn check_value(self, ty: &Type, path: &str) -> Result<(), String> {
        match ty {
            Type::Record(_) => self.require(Capability::Record, path),
            Type::RecordList(_) => self.require(Capability::RecordList, path),
            _ if HostScalar::get(ty).is_some() => Ok(()),
            _ if PORTABLE_SCALARS.iter().any(|v| v.list.as_ref() == Some(ty)) => {
                self.require(Capability::ScalarList, path)
            }
            // These two bridges handle the native value catalog directly.
            _ if self.supports(Capability::ExtendedValues) => Ok(()),
            _ => Err(format!(
                "{path}: {} bindings have no codec for XRack type {:?}",
                self.name(),
                ty.name()
            )),
        }
    }
}

impl HostSchema {
    /// Check all directions of an exported interface, including global members
    /// and types only used by a nested variant or a callable's result.
    pub fn validate_for(&self, target: HostTarget) -> Result<(), String> {
        self.validate()?;
        for (owner, component) in &self.components {
            if component.global {
                target.require(Capability::Global, owner)?;
            }
            for (name, property) in &component.properties {
                let path = format!("{owner}.{name}");
                target.require(Capability::Read, &path)?;
                if property.writable {
                    target.require(Capability::Write, &path)?;
                }
                target.check_value(&property.ty, &path)?;
            }
            for (name, call) in component.callables() {
                let path = format!("{owner}.{name}");
                let kind = match call.kind {
                    CallableKind::Callback => Capability::Callback,
                    CallableKind::Method => Capability::Method,
                    CallableKind::Signal => Capability::Signal,
                };
                target.require(kind, &path)?;
                for (i, parameter) in call.parameters.iter().enumerate() {
                    target.check_value(&parameter.ty, &format!("{path} argument {}", i + 1))?;
                }
                if let Some(ty) = call.result {
                    target.check_value(ty, &format!("{path} result"))?;
                }
            }
        }
        // Each declaration is checked once, regardless of how many component
        // properties or call signatures refer to it.
        for (name, record) in &self.records {
            if record.variants.is_empty() {
                target.require(Capability::Record, name)?;
                for field in &record.fields {
                    target.check_value(&field.ty, &format!("{name}.{}", field.name))?;
                }
            } else {
                target.require(Capability::Enum, name)?;
                for variant in &record.variants {
                    for field in &variant.fields {
                        target.check_value(
                            &field.ty,
                            &format!("{name}.{}.{}", variant.name, field.name),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}
