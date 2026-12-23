//! Emit compact native verifier tables from the language declarations.
//! Shared property groups are interned once. Per-item spans contain sorted
//! indices and the stable dialect enum is mapped explicitly, including aliases.
use std::{
    collections::BTreeMap,
    io::{self, Write},
};
use xrack_syntax::{
    ast::Type,
    builtins::ItemKind,
    item_schema::{Access, Capability, EventParameters, PropertyType},
};

fn mnemonic(ty: &Type) -> String {
    match ty {
        Type::Record(_) => "record".into(),
        Type::RecordList(_) => "recordlist".into(),
        _ => ty.name().into_owned(),
    }
}

fn property(kind: ItemKind, p: &xrack_syntax::item_schema::PropertyDecl) -> String {
    let ty = p.ty();
    let rule = match p.rule {
        PropertyType::ChoiceModel => "ChoiceModel",
        PropertyType::ValueRole => "ValueRole",
        PropertyType::SceneModel => "SceneModel",
        PropertyType::Target(_) => "Reference",
        PropertyType::Fixed => "Fixed",
    };
    let access = match p.access {
        Access::Binding => "Binding",
        Access::TwoWay => "TwoWay",
        Access::ReadOnly | Access::Output => "ReadOnly",
        Access::Internal => "Internal",
    };
    let effect = p.effect(kind);
    let percent = xrack_ir::semantic::item_relative_size(kind, p.name, &ty);
    let accepts = |actual: &Type| {
        xrack_syntax::property::PropertyId::parse(p.name)
            .is_some_and(|id| xrack_ir::builtin_schema::accepts_projection(kind, id, false, actual))
    };
    let record = accepts(&Type::Record("".into()));
    let list = accepts(&Type::RecordList("".into()));
    let material = accepts(&Type::MeshMaterial3D);
    format!(
        "{{{:?}, {:?}, Access::{access}, Rule::{rule}, PropertyEffect::{effect:?}, {percent}, {record}, {list}, {material}}}",
        p.name,
        mnemonic(&ty)
    )
}

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "// Generated from xrack-syntax item declarations. Do not edit."
    )?;
    let mut properties = BTreeMap::<String, u16>::new();
    let mut ids = Vec::new();
    let mut args = Vec::new();
    let mut events = Vec::new();
    let mut spans = Vec::new();
    for kind in ItemKind::language_items() {
        let decl = kind.declaration();
        let mut fields: Vec<_> = decl.properties().collect();
        fields.sort_unstable_by_key(|p| p.name);
        let start = ids.len();
        for p in fields {
            let next = u16::try_from(properties.len()).map_err(io::Error::other)?;
            ids.push(*properties.entry(property(kind, p)).or_insert(next));
        }
        let first = events.len();
        for event in decl.events {
            let offset = args.len();
            let (mode, count) = match event.parameters {
                EventParameters::Fixed(types) => {
                    // Parameters are stored as JSON source types, not dialect mnemonics.
                    for ty in types {
                        args.push(serde_json::to_string(ty)?);
                    }
                    ("Fixed", types.len())
                }
                EventParameters::ChoiceValue => ("ChoiceValue", 1),
                EventParameters::SceneDelegate => ("SceneDelegate", 2),
            };
            let returns = event.result.as_ref().map(mnemonic).unwrap_or_default();
            events.push(format!(
                "{{{:?}, Parameters::{mode}, {offset}, {}, {count}, {returns:?}}}",
                event.name,
                count - event.optional_tail
            ));
        }
        spans.push((kind, start, ids.len() - start, first, events.len() - first));
    }

    let mut fields: Vec<_> = properties.into_iter().collect();
    fields.sort_unstable_by_key(|(_, index)| *index);
    writeln!(out, "static constexpr Field kFields[] = {{")?;
    for (field, _) in fields {
        writeln!(out, "  {field},")?;
    }
    writeln!(out, "}};\nstatic constexpr uint16_t kFieldIds[] = {{")?;
    for chunk in ids.chunks(16) {
        for id in chunk {
            write!(out, "{id},")?;
        }
        writeln!(out)?;
    }
    writeln!(out, "}};\nstatic constexpr const char *kArguments[] = {{")?;
    for ty in args {
        writeln!(out, "  {ty},")?;
    }
    writeln!(out, "}};\nstatic constexpr Event kEvents[] = {{")?;
    for event in events {
        writeln!(out, "  {event},")?;
    }
    writeln!(out, "}};\nstatic constexpr Interface kInterfaces[] = {{")?;
    for (kind, start, count, first, len) in &spans {
        let mut features = Vec::new();
        for (feature, enabled) in [
            ("FixedChildren", kind.supports_fixed_children()),
            ("IndexedSelector", kind.is_indexed_selector()),
            ("FocusTarget", kind.is_focus_target()),
            ("PushButton", kind.is_push_button()),
            ("Editor", kind.declaration().has(Capability::TextEditing)),
            ("WindowItem", kind.declaration().has(Capability::Window)),
            ("Table", kind.declaration().has(Capability::Table)),
            (
                "RowSelection",
                kind.declaration().has(Capability::RowSelection),
            ),
            ("KeyedView", kind.declaration().has(Capability::KeyedView)),
            (
                "VirtualView",
                kind.declaration().has(Capability::IndexedView),
            ),
        ] {
            if enabled {
                features.push(feature);
            }
        }
        let mask = if features.is_empty() {
            "0".to_string()
        } else {
            features.join(" | ")
        };
        writeln!(
            out,
            "  {{{:?}, {start}, {count}, {first}, {len}, {mask}}},",
            kind.name()
        )?;
    }
    writeln!(
        out,
        "}};\nstatic const Interface *findInterface(ItemKind kind, llvm::StringRef alias) {{"
    )?;
    writeln!(out, "  if (!alias.empty()) {{")?;
    for (i, (kind, ..)) in spans.iter().enumerate() {
        if let Some(base) = kind.delegate_base() {
            writeln!(
                out,
                "    if (kind == ItemKind::{} && alias == {:?}) return &kInterfaces[{i}];",
                base.name(),
                kind.name()
            )?;
        }
    }
    writeln!(out, "    return nullptr;\n  }}\n  switch(kind) {{")?;
    for (i, (kind, ..)) in spans.iter().enumerate() {
        if kind.builtin_id().is_some() {
            writeln!(
                out,
                "    case ItemKind::{}: return &kInterfaces[{i}];",
                kind.name()
            )?;
        }
    }
    writeln!(out, "    default: return nullptr;\n  }}\n}}")?;
    writeln!(
        out,
        "static llvm::StringRef ownerNames(ItemKind kind) {{\n  switch (kind) {{"
    )?;
    for &part in ItemKind::BUILTINS {
        if part.control_part().is_some() {
            writeln!(
                out,
                "    case ItemKind::{}: return {:?};",
                part.name(),
                part.part_owner_names().join(" or ")
            )?;
        }
    }
    writeln!(out, "    default: return {{}};\n  }}\n}}")?;
    writeln!(
        out,
        "static bool acceptsOwner(ItemKind part, ItemKind owner) {{\n  switch (part) {{"
    )?;
    for &part in ItemKind::BUILTINS {
        if let Some(spec) = part.control_part() {
            let owners = spec
                .owners
                .iter()
                .map(|kind| format!("owner == ItemKind::{}", kind.name()))
                .collect::<Vec<_>>();
            writeln!(
                out,
                "    case ItemKind::{}: return {};",
                part.name(),
                owners.join(" || ")
            )?;
        }
    }
    writeln!(out, "    default: return false;\n  }}\n}}")?;
    out.flush()
}
