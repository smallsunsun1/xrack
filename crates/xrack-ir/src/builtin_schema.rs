//! Public surface of language items. The compiler supplies the semantic
//! predicates. Enumeration is lazy so compiling one document does not require
//! materializing a cross product of every item and every possible property.
mod events;
pub(crate) mod methods;
mod properties;

pub use events::{EventParameters, EventSpec};
pub use properties::{PropertyAccess, PropertySpec, PropertyType, ReadKind};
use std::{
    collections::HashMap,
    sync::{LazyLock, OnceLock},
};
use xrack_syntax::builtins::{BuiltinSignature, ItemKind};
pub use xrack_syntax::property::PropertyId;

pub struct MethodSpec {
    pub signature: &'static BuiltinSignature,
    /// Side effects are available in handlers, not ordinary expressions.
    pub handler_only: bool,
    /// Some commands require one stable receiver outside a row.
    pub repeated: bool,
    /// Inherited spatial and camera operations remain visible on user components.
    pub inherited: bool,
}

pub struct BuiltinSpec {
    pub kind: ItemKind,
    pub properties: Vec<PropertySpec>,
    pub events: Vec<EventSpec>,
    pub methods: Vec<MethodSpec>,
}

static ITEMS: LazyLock<HashMap<ItemKind, OnceLock<BuiltinSpec>>> = LazyLock::new(|| {
    ItemKind::language_items()
        .map(|kind| (kind, OnceLock::new()))
        .collect()
});

pub fn get(kind: ItemKind) -> Option<&'static BuiltinSpec> {
    ITEMS.get(&kind).map(|entry| {
        entry.get_or_init(|| BuiltinSpec {
            kind,
            properties: PropertyId::public()
                .filter_map(|id| PropertySpec::resolve(kind, id))
                .collect(),
            events: events::for_item(kind),
            methods: methods::for_item(kind),
        })
    })
}

pub fn named(name: &str) -> Option<&'static BuiltinSpec> {
    get(ItemKind::from_name(name)?)
}

pub fn all() -> impl Iterator<Item = &'static BuiltinSpec> {
    ItemKind::language_items().filter_map(get)
}

impl BuiltinSpec {
    pub fn property(&self, name: &str) -> Option<&PropertySpec> {
        self.properties
            .binary_search_by_key(&name, |property| property.name())
            .ok()
            .map(|i| &self.properties[i])
    }

    pub fn event(&self, name: &str) -> Option<&EventSpec> {
        self.events.iter().find(|e| e.name == name)
    }

    pub fn method(&self, name: &str) -> Option<&MethodSpec> {
        self.methods.iter().find(|m| m.signature.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use xrack_syntax::item_schema::Access;

    #[test]
    fn every_public_item_has_a_consistent_interface() {
        let mut kinds = BTreeSet::new();
        for spec in all() {
            let kind = spec.kind;
            assert!(kinds.insert(kind));
            assert_eq!(named(kind.name()).unwrap().kind, kind);
            for property in &spec.properties {
                let name = property.name();
                assert_eq!(PropertyId::parse(name), Some(property.id));
                assert_eq!(spec.property(name).unwrap().id, property.id);
                assert!(
                    !property.access.two_way || property.access.bindable,
                    "{kind}.{name}"
                );
                assert!(
                    property.access.bindable || property.access.readable.is_some(),
                    "{kind}.{name}"
                );
            }
            for decl in kind.declaration().properties {
                let prop = spec.property(decl.name).unwrap();
                assert_eq!(prop.ty, decl.ty);
                assert_eq!(prop.access.bindable, decl.access != Access::ReadOnly);
                assert_eq!(prop.access.two_way, decl.access == Access::TwoWay);
            }
            for decl in kind.declaration().events {
                assert!(spec.event(decl.name).is_some(), "{kind}.{}", decl.name);
            }
            let mut events = BTreeSet::new();
            for event in &spec.events {
                assert!(events.insert(event.name), "{kind}.{}", event.name);
                assert!(crate::semantic::item_builtin_event(kind, event.name));
                if let EventParameters::Fixed(types) = event.parameters {
                    assert!(
                        event.labels.is_empty() || types.len() == event.labels.len(),
                        "{kind}.{}",
                        event.name
                    );
                    assert!(event.optional_tail <= types.len());
                }
            }
            let mut methods = BTreeSet::new();
            for method in &spec.methods {
                let sig = method.signature;
                assert!(
                    methods.insert((sig.name, sig.parameters)),
                    "{kind}.{}",
                    sig.name
                );
            }
            assert!(spec.property("__column-rank").is_none());
        }
        assert_eq!(kinds.len(), ItemKind::language_items().count());
        assert_eq!(
            PropertyId::parse("__column-rank"),
            Some(PropertyId::COLUMN_RANK)
        );
        assert!(PropertyId::parse("my-user-property").is_none());
    }
}
