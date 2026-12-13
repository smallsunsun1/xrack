//! Per-kind, lazily materialized view of the language declarations.
mod context;
mod events;
mod methods;
mod properties;

pub use context::{ChoiceModel, ItemContext};
pub use events::{EventParameters, EventSpec};
pub use properties::{PropertyAccess, PropertySpec, PropertyType, ReadKind, accepts_projection};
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
    /// Inherited spatial and camera operations remain visible on user components.
    pub inherited: bool,
}

pub struct BuiltinSpec {
    pub kind: ItemKind,
    pub properties: Vec<PropertySpec>,
    pub events: Vec<&'static EventSpec>,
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
            properties: {
                let mut properties: Vec<_> = kind
                    .declaration()
                    .properties()
                    .filter_map(|p| PropertySpec::resolve(kind, p))
                    .collect();
                properties.sort_unstable_by_key(PropertySpec::name);
                properties
            },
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
        self.events.iter().copied().find(|e| e.name == name)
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
    fn declaration_coverage_and_compiler_access_agree_in_both_directions() {
        use crate::semantic;
        let public = PropertyId::public().collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        let mut declarations = BTreeSet::new();
        for kind in ItemKind::language_items() {
            let decl = kind.declaration();
            assert!(
                declarations.insert(std::ptr::from_ref(decl)),
                "missing declaration for {kind}"
            );
            let spec = get(kind).unwrap();
            for p in &spec.properties {
                assert!(public.contains(&p.id));
                seen.insert(p.id);
                let compiler = semantic::builtin_property_info(kind.name(), p.name()).unwrap();
                assert_eq!(compiler.ty, p.ty, "{kind}.{}", p.name());
                assert_eq!(compiler.writable, p.access.bindable, "{kind}.{}", p.name());
                assert_eq!(
                    semantic::two_way_type(kind.name(), p.name(), None).is_some(),
                    p.access.two_way,
                    "{kind}.{}",
                    p.name()
                );
            }
            for event in decl.events {
                let exposed = spec.event(event.name).is_some();
                assert_eq!(
                    exposed,
                    event.route != xrack_syntax::item_schema::EventRoute::Internal
                );
                assert!(semantic::item_builtin_event(kind, event.name));
                if let EventParameters::Fixed(expected) = event.parameters {
                    let params =
                        semantic::item_event_parameters(kind, event.name, None, Default::default())
                            .unwrap();
                    assert_eq!(params, &expected[..expected.len() - event.optional_tail]);
                }
            }
            decl.for_each_method(|signature, _| {
                assert!(
                    spec.methods
                        .iter()
                        .any(|method| method.signature.signature() == signature.signature()),
                    "{kind}.{}",
                    signature.name
                );
            });
        }
        assert_eq!(seen, public);
    }

    #[test]
    fn declaration_indexes_round_trip_all_fields_including_internal_ones() {
        for kind in ItemKind::language_items() {
            let declaration = kind.declaration();
            for field in declaration.properties() {
                let id = PropertyId::parse(field.name).unwrap();
                for found in [
                    declaration.property(field.name),
                    declaration.property_by_id(id),
                ] {
                    assert!(
                        found.is_some_and(|p| std::ptr::eq(p, field)),
                        "wrong declaration for {kind}.{}",
                        field.name
                    );
                }
            }
            let present = declaration
                .properties()
                .map(|field| field.name)
                .collect::<BTreeSet<_>>();
            for id in PropertyId::public() {
                assert_eq!(
                    declaration.property_by_id(id).is_some(),
                    present.contains(id.name()),
                    "{kind}.{}",
                    id.name()
                );
            }
            assert!(declaration.property("my-user-property").is_none());
        }
    }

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
            let mut seen = BTreeSet::new();
            for decl in kind.declaration().properties() {
                assert!(
                    seen.insert(decl.name),
                    "duplicate declaration {kind}.{}",
                    decl.name
                );
                if decl.access == Access::Internal {
                    assert!(spec.property(decl.name).is_none());
                    continue;
                }

                let prop = spec.property(decl.name).unwrap();
                assert_eq!(prop.ty, decl.ty());
                assert_eq!(prop.access.bindable, decl.bindable());
                assert_eq!(prop.access.two_way, decl.access == Access::TwoWay);
            }
            for decl in kind
                .declaration()
                .events
                .iter()
                .filter(|e| e.route != xrack_syntax::item_schema::EventRoute::Internal)
            {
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
