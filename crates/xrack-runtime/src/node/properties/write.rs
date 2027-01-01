//! Type checking at the host and compiled binding boundaries.
use super::*;
use crate::{Node, NodeBuilder, NodeEdit, Value, node::edit::InputSink};
use std::marker::PhantomData;
use xrack_syntax::{
    ast::Type,
    item_schema::{BindingPlan, SceneInput},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("expected {expected} properties, got {actual}")]
pub struct ItemMismatch {
    pub expected: ItemKind,
    pub actual: ItemKind,
}

/// Pair a control descriptor with borrowed fields from the same frame.
/// Generic controls can request the common set. Dedicated control groups
/// are registered by the scene generator and validate the concrete variant.
pub trait ItemSchema<D: ?Sized> {
    fn try_props<'n>(descriptor: &D, node: &'n Node) -> Result<&'n Self, ItemMismatch>;
}

impl<D: ?Sized> ItemSchema<D> for CommonProperties {
    #[inline]
    fn try_props<'n>(_: &D, node: &'n Node) -> Result<&'n Self, ItemMismatch> {
        Ok(node.common_properties())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PropertyError {
    #[error("unknown property {kind}.{name}")]
    Unknown { kind: ItemKind, name: Box<str> },
    #[error("{kind}.{name} is not a writable input")]
    ReadOnly { kind: ItemKind, name: &'static str },
    #[error("{kind}.{name} requires a prepared scene resource")]
    Projection { kind: ItemKind, name: &'static str },
    #[error("cannot write {expected}.{name} on {actual}")]
    Owner {
        expected: ItemKind,
        actual: ItemKind,
        name: &'static str,
    },
    #[error("invalid {kind}.{name}: expected {expected}")]
    Type {
        kind: ItemKind,
        name: &'static str,
        expected: String,
    },
}

impl PropertyError {
    #[cold]
    pub(in crate::node) fn invalid(kind: ItemKind, key: PropertyKey<'_>) -> Self {
        match key.id() {
            Some(id) => Self::mismatch(kind, id),
            None => Self::Unknown {
                kind,
                name: key.name().into(),
            },
        }
    }
    #[cold]
    pub(in crate::node) fn report(&self) {
        tracing::error!(target:"xrack::ui", error=%self, "invalid prepared scene input");
    }

    #[cold]
    pub(crate) fn mismatch(kind: ItemKind, id: PropertyId) -> Self {
        let expected = kind.declaration().property_by_id(id).map_or_else(
            || "declared input".to_owned(),
            |p| p.ty().name().into_owned(),
        );
        Self::Type {
            kind,
            name: id.name(),
            expected,
        }
    }
}

/// A binding retains the converter selected when the program was loaded.
/// The same check applies to literals and to each subsequent evaluation.
#[derive(Debug)]
enum Check {
    Direct(fn(PropertyRef<'_>) -> bool),
    Record(Box<str>),
    Records(Box<str>),
    Choice,
    Computed,
    Projected,
    Unknown,
    Custom(&'static str),
    Instance,
    Open,
    Unsupported,
}

impl Check {
    fn declared(decl: &xrack_syntax::item_schema::PropertyDecl) -> Self {
        match decl.scene_input() {
            SceneInput::Integer => Self::Direct(|v| matches!(v, PropertyRef::Int(_))),
            SceneInput::Number => Self::Direct(|v| matches!(v, PropertyRef::Float(_))),
            SceneInput::Dimension => {
                Self::Direct(|v| matches!(v, PropertyRef::Length(_) | PropertyRef::Percent(_)))
            }
            SceneInput::Bool => Self::Direct(|v| matches!(v, PropertyRef::Bool(_))),
            SceneInput::Color => Self::Direct(|v| matches!(v, PropertyRef::Color(_))),
            SceneInput::Brush => {
                Self::Direct(|v| matches!(v, PropertyRef::Color(_) | PropertyRef::Brush(_)))
            }
            SceneInput::Text => Self::Direct(|v| matches!(v, PropertyRef::String(_))),
            SceneInput::Choice => Self::Choice,
            SceneInput::ValueRole => Self::Open,
            SceneInput::Computed => Self::Computed,
            // These bindings have already produced the scene representation
            // at the expression boundary. Other plans need a projector.
            SceneInput::Projected if decl.plan != BindingPlan::Direct => match decl.plan {
                BindingPlan::Uniforms | BindingPlan::Settings | BindingPlan::Scissor => {
                    Self::Direct(|v| matches!(v, PropertyRef::Record(_)))
                }
                BindingPlan::GameActions => {
                    Self::Direct(|v| matches!(v, PropertyRef::RecordList(_)))
                }
                BindingPlan::PreloadModel => {
                    Self::Direct(|v| matches!(v, PropertyRef::SceneObjects(_)))
                }
                _ => Self::Projected,
            },
            SceneInput::Projected => match decl.ty() {
                Type::Record(name) => Self::Record(name),
                Type::RecordList(name) => Self::Records(name),
                ty => blocks::validator(&ty).map_or(Self::Unsupported, Self::Direct),
            },
        }
    }
}

#[derive(Debug)]
pub struct InputField {
    id: PropertyId,
    source: Option<&'static ItemKind>,
    projected: bool,
    check: Check,
}

impl InputField {
    pub fn id(&self) -> PropertyId {
        self.id
    }

    #[doc(hidden)]
    pub fn for_binding(kind: Option<ItemKind>, id: PropertyId) -> Self {
        // Bindings are declared on the source element but written to its
        // materialized node. Keep the source converter even for delegates.
        Self::prepare(
            kind,
            kind.map(|k| xrack_syntax::builtins::scene_element(k).0),
            id,
        )
    }

    pub fn resolve(kind: ItemKind, id: PropertyId) -> Self {
        Self::prepare(Some(kind), Some(kind), id)
    }

    fn prepare(source: Option<ItemKind>, target: Option<ItemKind>, id: PropertyId) -> Self {
        let check = match source {
            Some(k) => k.declaration().property_by_id(id).map_or_else(
                || {
                    if let ItemKind::Other(name) = k {
                        Check::Custom(name)
                    } else if open_item(k) {
                        Check::Open
                    } else {
                        Check::Unknown
                    }
                },
                Check::declared,
            ),
            // A component instance retains the kind of its root. Validate
            // placement on that root when it actually becomes available.
            None => Check::Instance,
        };
        Self {
            id,
            source: source.and_then(blocks::owner),
            projected: target != source,
            check,
        }
    }

    pub fn check(&self, kind: ItemKind, value: &Value) -> Result<(), PropertyError> {
        self.check_ref(kind, value.property_ref())
    }

    pub(super) fn check_ref(
        &self,
        kind: ItemKind,
        value: PropertyRef<'_>,
    ) -> Result<(), PropertyError> {
        let declared = match &self.check {
            Check::Custom(name) => ItemKind::Other(name),
            _ => self.source.copied().unwrap_or(kind),
        };
        let expected = if self.projected {
            xrack_syntax::builtins::scene_element(declared).0
        } else {
            declared
        };
        if expected != kind {
            return Err(PropertyError::Owner {
                expected,
                actual: kind,
                name: self.id.name(),
            });
        }
        // Resolve type diagnostics against the declaration even if the
        // physical receiver does not expose this property.
        let kind = declared;
        let valid = match &self.check {
            Check::Direct(accepts) => accepts(value),
            Check::Record(name) => {
                matches!(value,PropertyRef::Record(record) if record.name()==name.as_ref())
            }
            Check::Records(name) => {
                matches!(value,PropertyRef::RecordList(records) if records.name()==name.as_ref())
            }
            Check::Choice => matches!(
                value,
                PropertyRef::StringList(_) | PropertyRef::StringModel(_) | PropertyRef::Choice(_)
            ),
            Check::Computed => {
                return Err(PropertyError::ReadOnly {
                    kind,
                    name: self.id.name(),
                });
            }
            Check::Open | Check::Custom(_) => true,
            Check::Instance => return Self::resolve(kind, self.id).check_ref(kind, value),
            Check::Unknown => {
                return Err(PropertyError::Unknown {
                    kind,
                    name: self.id.name().into(),
                });
            }
            Check::Projected => {
                return Err(PropertyError::Projection {
                    kind,
                    name: self.id.name(),
                });
            }
            Check::Unsupported => false,
        };
        if valid {
            Ok(())
        } else {
            Err(PropertyError::mismatch(kind, self.id))
        }
    }
    #[doc(hidden)]
    pub fn convert(&self, kind: ItemKind, value: Value) -> Result<PropertyValue, PropertyError> {
        if matches!(self.check, Check::Instance) {
            return Self::resolve(kind, self.id).convert(kind, value);
        }
        self.check(kind, &value)?;
        if matches!(self.check, Check::Choice)
            && let Value::StringModel(model) = value
        {
            return Ok(crate::ChoiceSnapshot::from_model(model).into());
        }
        Ok(PropertyValue::from_expression(value))
    }

    #[doc(hidden)]
    pub fn write(&self, node: &mut Node, value: Value) -> Result<bool, PropertyError> {
        let value = self.convert(node.kind, value)?;
        node.checked_input(self.id.into(), Some(value))
    }
}

#[cfg(test)]
#[test]
fn all_direct_bindings_have_a_validator() {
    for kind in ItemKind::language_items() {
        for decl in kind.declaration().properties() {
            let check = Check::declared(decl);
            assert!(!matches!(check, Check::Unsupported), "{kind}.{}", decl.name);
            if !decl.is_visual_binding() {
                assert!(matches!(check, Check::Computed), "{kind}.{}", decl.name);
            }
        }
    }
}

impl Node {
    #[inline]
    pub fn common_properties(&self) -> &CommonProperties {
        self.properties.common()
    }
    #[inline]
    pub fn geometry(&self) -> &Geometry {
        &self.common_properties().geometry
    }
}

// A host may obtain keys from a buffer that expires before child edits commit.
// The edit sink takes ownership only of changed extension names.
macro_rules! dynamic_inputs {
    ($receiver:ty) => {
        impl $receiver {
            /// A valid no-op returns Ok(false). The node remains shared on error.
            pub fn try_set_property<'a>(
                &mut self,
                key: impl Into<PropertyKey<'a>>,
                value: Value,
            ) -> Result<bool, PropertyError> {
                let key = key.into();
                let input = external_input(self.owner(), key, Some(value))?;
                self.checked_input(key, input)
            }

            /// Removal observes the same owner and access rules as assignment.
            pub fn try_clear_property<'a>(
                &mut self,
                key: impl Into<PropertyKey<'a>>,
            ) -> Result<bool, PropertyError> {
                let key = key.into();
                let input = external_input(self.owner(), key, None)?;
                self.checked_input(key, input)
            }

            /// Validate the complete batch before publishing the first write.
            /// Repeated fields are applied in source order.
            pub fn try_set_properties<'a, K: Into<PropertyKey<'a>>>(
                &mut self,
                inputs: impl IntoIterator<Item = (K, Value)>,
            ) -> Result<bool, PropertyError> {
                let inputs = inputs.into_iter();
                let mut prepared = Vec::new();
                let kind = self.owner();
                for (key, value) in inputs {
                    let key = key.into();
                    let input = external_input(kind, key, Some(value))?;
                    if let Some(value) = &input {
                        let fields = self.inputs();
                        if !fields.accepts(fields.locate(key), value) {
                            return Err(PropertyError::invalid(kind, key));
                        }
                    }
                    prepared.push((key, input));
                }
                let mut changed = false;
                for (key, input) in prepared {
                    changed |= self.checked_input(key, input)?;
                }
                Ok(changed)
            }
        }
    };
}
dynamic_inputs!(NodeBuilder);
dynamic_inputs!(Node);
dynamic_inputs!(NodeEdit<'_>);

impl NodeBuilder {
    pub fn try_property<'a>(
        mut self,
        key: impl Into<PropertyKey<'a>>,
        value: Value,
    ) -> Result<Self, PropertyError> {
        self.try_set_property(key, value)?;
        Ok(self)
    }
}

fn open_item(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Other(_) | ItemKind::CustomItem)
}

/// Public bindings check access independently of the renderer's right to
/// install projections and observations. Never detach before conversion.
fn external_input(
    kind: ItemKind,
    key: PropertyKey<'_>,
    value: Option<Value>,
) -> Result<Option<PropertyValue>, PropertyError> {
    let Some((id, decl)) = key
        .id()
        .and_then(|id| Some((id, kind.declaration().property_by_id(id)?)))
    else {
        if open_item(kind) {
            return Ok(value.map(PropertyValue::from_expression));
        }
        return Err(PropertyError::Unknown {
            kind,
            name: key.name().into(),
        });
    };
    let field = InputField::writable(kind, id, decl)?;
    value.map(|v| field.convert(kind, v)).transpose()
}

impl InputField {
    fn writable(
        kind: ItemKind,
        id: PropertyId,
        decl: &xrack_syntax::item_schema::PropertyDecl,
    ) -> Result<Self, PropertyError> {
        if !decl.bindable() || !decl.is_visual_binding() {
            return Err(PropertyError::ReadOnly {
                kind,
                name: id.name(),
            });
        }
        if !decl.writable_scene_input() {
            return Err(PropertyError::Projection {
                kind,
                name: id.name(),
            });
        }
        Ok(Self {
            id,
            source: blocks::owner(kind),
            projected: false,
            check: Check::declared(decl),
        })
    }
}

/// A typed writer cannot outlive its builder or edit transaction.
pub struct PropertyWriter<'a, B> {
    writer: &'a mut dyn crate::node::edit::InputSink,
    marker: PhantomData<B>,
}

impl<'a, B> PropertyWriter<'a, B> {
    pub(super) fn new(writer: &'a mut dyn crate::node::edit::InputSink) -> Self {
        Self {
            writer,
            marker: PhantomData,
        }
    }

    #[inline]
    pub(super) fn apply<T: FieldValue>(&mut self, fields: &[SceneField<T>], value: T) -> bool {
        let Some(&field) = fields
            .iter()
            .find(|field| field.supports(self.writer.owner()))
        else {
            // The descriptor shares a block with a narrower alias.
            return false;
        };
        match field.write_checked(self.writer, value.encode_field()) {
            Ok(changed) => changed,
            Err(error) => {
                error.report();
                false
            }
        }
    }
}

impl NodeBuilder {
    pub fn common_inputs(&mut self) -> PropertyWriter<'_, CommonProperties> {
        PropertyWriter::new(self)
    }
}
impl NodeEdit<'_> {
    pub fn common_inputs(&mut self) -> PropertyWriter<'_, CommonProperties> {
        PropertyWriter::new(self)
    }
}
