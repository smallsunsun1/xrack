//! Generate field blocks, typed keys and receiver registration from the
//! language catalog. This module runs only in the build tool.
mod fields;
use super::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};
use xrack_syntax::{
    ast::Type,
    builtins::ItemKind,
    item_schema::{
        Access, BindingPlan, ControlBehavior, PropertyDecl, PropertyDefault, SceneInput,
    },
    property::PropertyId,
};

pub(super) fn generate() -> Result<String> {
    let nominal = check_declarations()?;
    let mut source = String::from("// Generated from xrack_syntax::item_schema.\n");
    // Rust variant identifiers are independent of source aliases and wire names.
    // Missing representations are surfaced when compiling the generated match.
    writeln!(
        source,
        "nominal_inputs! {{ {} }}",
        nominal.into_iter().collect::<Vec<_>>().join(" ")
    )?;
    let groups = xrack_syntax::item_schema::fields::groups();
    emit_block(&mut source, COMMON, &groups)?;
    for &family in FAMILIES {
        emit_block(&mut source, family, &groups)?;
    }
    emit_registry(&mut source)?;
    fields::emit(&mut source, groups)?;
    Ok(source)
}

fn check_declarations() -> Result<BTreeSet<&'static str>> {
    let mut nominal = BTreeSet::new();
    for kind in ItemKind::language_items() {
        let mut names = BTreeSet::new();
        let mut fields = BTreeSet::new();
        for decl in kind.declaration().properties() {
            if !names.insert(decl.name) || PropertyId::parse(decl.name).is_none() {
                return Err(format!("duplicate or unknown property {kind}.{}", decl.name).into());
            }
            if !fields.insert(identifier(decl.name)) {
                return Err(format!("Rust field collision on {kind}.{}", decl.name).into());
            }
            if decl.plan == BindingPlan::Direct && decl.scene_input() == SceneInput::Projected {
                let ty = decl.ty();
                if !matches!(
                    ty,
                    Type::Record(_)
                        | Type::RecordList(_)
                        | Type::SceneModel3D
                        | Type::Image
                        | Type::DateList
                        | Type::StringList
                        | Type::IntList
                ) {
                    nominal.insert(ty.variant_name());
                }
            }
            use PropertyDefault as Default;
            let valid = match decl.default {
                Default::Absent | Default::Context => decl.access != Access::Output,
                Default::Bool(_) => decl.scene_input() == SceneInput::Bool,
                Default::Number(n) => n.is_finite() && decl.scene_input() == SceneInput::Number,
                Default::Integer(_) => decl.scene_input() == SceneInput::Integer,
                Default::Computed => decl.scene_input() == SceneInput::Computed,
            };
            if !valid {
                return Err(format!("invalid default for {kind}.{}", decl.name).into());
            }
        }
    }
    Ok(nominal)
}

fn identifier(name: &str) -> String {
    name.replace('-', "_")
}

// This table selects dense storage only. The declarations in xrack-syntax
// own input types, defaults, permissions and update effects. Each row also
// generates the descriptor registration. The first kind owns the fields.
#[derive(Clone, Copy)]
struct Family {
    name: &'static str,
    owners: &'static [ItemKind],
    fields: &'static [PropertyId],
    registry: &'static str,
    options: &'static str,
    shared_behavior: Option<ControlBehavior>,
}

macro_rules! family {
    ($descriptor:ident ($mode:ident $props:ident) {
        access: $read:ident, $write:ident;
        kinds: $first:ident $(| $next:ident)*;
        $(shared_behavior: $behavior:ident;)?
        $(variants: $($style:ident => $tag:ident),+;)?
        $(scope: $scope:ident;)?
        fields: $($id:ident),+;
    }) => {
        Family {
            name: stringify!($props),
            owners: &[ItemKind::$first, $(ItemKind::$next),*],
            fields: &[$(PropertyId::$id),*],
            registry: concat!(
                stringify!($descriptor($mode $props)), "{ access: ",
                stringify!($read),", ", stringify!($read),"_properties, ",stringify!($write),"; ",
                stringify!(kinds: $first $(| $next)*),
            ),
            shared_behavior:family!(@shared $($behavior)?),
            options:concat!(
                ";",
                $(stringify!(variants: $($style => $tag),+;),)?
                $(stringify!(scope: $scope;),)?
                "}"
            ),
        }
    };
    (@shared)=>{None};
    (@shared $behavior:ident)=>{Some(ControlBehavior::$behavior)};
}

const COMMON: Family = Family {
    name: "CommonProperties",
    owners: &[ItemKind::Rectangle, ItemKind::ComboBox],
    fields: &[
        PropertyId::X,
        PropertyId::Y,
        PropertyId::WIDTH,
        PropertyId::HEIGHT,
        PropertyId::VISIBLE,
        PropertyId::OPACITY,
        PropertyId::CLIP,
        PropertyId::ENABLED,
        PropertyId::Z,
    ],
    registry: "",
    options: "",
    shared_behavior: None,
};

const FAMILIES: &[Family] = &[
    family!(Rectangle(Inline RectangleProperties) {
        access: rectangle, rectangle;
        kinds: Rectangle | ControlBackground;
        fields: BACKGROUND, BORDER_COLOR, BORDER_WIDTH, BORDER_RADIUS;
    }),
    family!(ButtonStyle(Inline ButtonProperties) {
        access: button, button;
        kinds: Button | RoundButton | ToolButton | DelayButton | DialogButton;
        variants: Push => Button, Round => RoundButton, Tool => ToolButton, Delay => DelayButton, Dialog => DialogButton;
        fields: BACKGROUND, TEXT;
    }),
    family!(Text(Shared TextProperties) {
        access: text, label;
        kinds: Label | Text | StyledText;
        variants: Label => Label, Plain => Text, Styled => StyledText;
        fields: TEXT, COLOR, FONT_SIZE, WRAP, MAX_LINES, OVERFLOW, HORIZONTAL_ALIGNMENT, VERTICAL_ALIGNMENT;
    }),
    family!(ComboBox(Shared ComboBoxProperties) {
        access: combo_box, combo_box;
        kinds: ComboBox;
        fields: CURRENT_INDEX, CURRENT_VALUE, EDIT_TEXT, MODEL;
    }),
    family!(Slider(Inline SliderProperties) {
        access: slider, slider;
        kinds: Slider | RangeSlider;
        fields: LIVE;
    }),
    family!(Toggle(Inline ToggleProperties) {
        access: toggle, toggle;
        kinds: CheckBox | RadioButton | Switch;
        scope: Layout;
        fields: CHECKED, TEXT;
    }),
    family!(PageIndicator(Inline PageIndicatorProperties) {
        access: page_indicator, page_indicator;
        kinds: PageIndicator;
        shared_behavior: IndexedSelection;
        scope: Layout;
        fields: INTERACTIVE, COLOR, CURRENT_COLOR;
    }),
    family!(Interactive(Inline InteractiveProperties) {
        access: interactive, interactive;
        kinds: ScrollBar | ScrollIndicator | SwipeView | StackView;
        scope: Layout;
        fields: INTERACTIVE;
    }),
    family!(ToolSeparator(Shared ToolSeparatorProperties) {
        access: tool_separator, tool_separator;
        kinds: ToolSeparator;
        scope: Layout;
        fields: COLOR, PADDING, STROKE_WIDTH;
    }),
    family!(Native(Inline CustomItemProperties) {
        access: custom_item, custom_item;
        kinds: CustomItem;
        fields: FOCUSABLE;
    }),
];

impl Family {
    fn common(self) -> bool {
        self.registry.is_empty()
    }
    fn owner(self) -> ItemKind {
        self.owners[0]
    }

    fn includes(self, id: PropertyId, decl: &PropertyDecl) -> bool {
        if !decl.bindable() || !decl.is_visual_binding() {
            return false;
        }
        if self.fields.contains(&id) {
            return true;
        }
        // New local booleans on block owners only need their declaration.
        !self.common()
            && !COMMON.fields.contains(&id)
            && decl.scene_input() == SceneInput::Bool
            && self
                .owner()
                .declaration()
                .local
                .iter()
                .any(|p| std::ptr::eq(p, decl))
    }
}

fn emit_registry(out: &mut String) -> Result<()> {
    out.push_str("macro_rules! scene_registry { ($register:ident) => { $register! {\n");
    let mut kinds = BTreeSet::new();
    for family in FAMILIES {
        for kind in family.owners {
            if !kinds.insert(*kind) {
                return Err(format!("duplicate property family for {kind}").into());
            }
        }
        out.push_str(family.registry);
        // Open behaviors dispatch through one typed layout descriptor.
        // Expand their receiver list at build time, with no extra per-node
        // branch. Verify the shared field contract before emitting the tag.
        if let Some(behavior) = family.shared_behavior {
            let source = family.owner();
            if source.behavior() != behavior {
                return Err(format!("inconsistent behavior for {source}").into());
            }
            for kind in ItemKind::language_items()
                .filter(|k| k.behavior() == behavior && !family.owners.contains(k))
            {
                if !kinds.insert(kind) {
                    return Err(format!("duplicate property family for {kind}").into());
                }
                for field in source.declaration().local {
                    let matches = kind.declaration().property(field.name).is_some_and(|p| {
                        p.access == field.access
                            && p.rule == field.rule
                            && p.plan == field.plan
                            && p.default == field.default
                            && p.ty() == field.ty()
                    });
                    if !matches {
                        return Err(format!(
                            "{kind}.{} must match {source} for {behavior:?}",
                            field.name
                        )
                        .into());
                    }
                }
                write!(out, " | {kind}")?;
            }
        }
        writeln!(out, "{}", family.options)?;
    }
    out.push_str("} }; }\npub(super) use scene_registry;\n");
    // Delegates do not carry a wire ID. A promoted constant identifies all
    // language items equally without putting a full ItemKind in each binding.
    out.push_str("pub(super) fn owner(kind:crate::ItemKind)->Option<&'static crate::ItemKind> { use crate::ItemKind::*; match kind {\n");
    for kind in ItemKind::language_items() {
        writeln!(out, "{kind}=>Some(&{kind}),")?;
    }
    out.push_str("_=>None } }\n");
    Ok(())
}

struct Field {
    name: String,
    ty: &'static str,
    initial: String,
    input: &'static str,
}

fn field(family: Family, id: PropertyId, decl: &PropertyDecl) -> Result<Field> {
    let mut name = identifier(decl.name);
    let (ty, initial, input) = match (decl.scene_input(), decl.default) {
        (SceneInput::Bool, PropertyDefault::Bool(b)) => ("bool", b.to_string(), "bool"),
        (SceneInput::Bool, _) => ("Option<bool>", "None".into(), "bool"),
        (SceneInput::Number, PropertyDefault::Number(n)) => ("f64", format!("{n:?}"), "f64"),
        (SceneInput::Integer, _) => {
            if id == PropertyId::CURRENT_INDEX {
                name = "declared_index".into();
            }
            ("Option<i64>", "None".into(), "i64")
        }
        (SceneInput::Dimension, _) => ("Dimension", "Dimension::Auto".into(), "Dimension"),
        (SceneInput::Text, _) if family.owner() == ItemKind::Label && id == PropertyId::TEXT => {
            ("TextContent", "TextContent::Absent".into(), "String")
        }
        (SceneInput::Text, _) => ("Option<Rc<String>>", "None".into(), "String"),
        (SceneInput::Color, _) => ("Option<Color>", "None".into(), "Color"),
        (SceneInput::Brush, _) => ("Option<SurfacePaint>", "None".into(), "Brush"),
        (SceneInput::ValueRole, _) => ("Option<Rc<Value>>", "None".into(), "Value"),
        (SceneInput::Choice, _) => (
            "Option<Rc<ChoiceSnapshot>>",
            "None".into(),
            "ChoiceSnapshot",
        ),
        (SceneInput::Projected, _) => match decl.ty() {
            xrack_syntax::ast::Type::TextWrap => ("Option<TextWrap>", "None".into(), "TextWrap"),
            xrack_syntax::ast::Type::TextOverflow => {
                ("Option<TextOverflow>", "None".into(), "TextOverflow")
            }
            xrack_syntax::ast::Type::TextHorizontalAlignment => (
                "Option<TextHorizontalAlignment>",
                "None".into(),
                "TextHorizontalAlignment",
            ),
            xrack_syntax::ast::Type::TextVerticalAlignment => (
                "Option<TextVerticalAlignment>",
                "None".into(),
                "TextVerticalAlignment",
            ),
            _ => return Err(format!("missing field codec for {}", decl.name).into()),
        },
        _ => return Err(format!("unsupported storage for {}", decl.name).into()),
    };
    Ok(Field {
        name,
        ty,
        initial,
        input,
    })
}

fn emit_block(
    out: &mut String,
    family: Family,
    groups: &[xrack_syntax::item_schema::fields::FieldGroup],
) -> Result<()> {
    let mut fields = BTreeMap::new();
    let mut names = BTreeSet::new();
    let owners: &[ItemKind] = if family.common() {
        family.owners
    } else {
        &[family.owner()]
    };
    for kind in owners {
        for p in kind.declaration().properties() {
            let id = PropertyId::parse(p.name).ok_or(p.name)?;
            if !family.includes(id, p) {
                continue;
            }
            if id == PropertyId::CURRENT_INDEX && family.owner() == ItemKind::ComboBox {
                let PropertyDefault::Integer(index) = p.default else {
                    return Err("ComboBox.current-index needs an initial index".into());
                };
                writeln!(
                    out,
                    "impl ComboBoxProperties {{pub const DEFAULT_INDEX:i64={index};}}"
                )?;
            }
            if fields.contains_key(&id) {
                continue;
            }
            let value = field(family, id, p)?;
            if !names.insert(value.name.clone()) {
                return Err(format!("{} field collision: {}", family.name, value.name).into());
            }
            fields.insert(id, value);
        }
    }
    for id in family.fields {
        if !fields.contains_key(id) {
            return Err(format!("missing input {}.{}", family.name, id.name()).into());
        }
    }
    if fields.len() > 32 {
        return Err(format!("split {} into smaller property groups", family.name).into());
    }
    let name = family.name;
    // Most rectangles have just a solid fill. Keep it in the node, and
    // allocate the rest of that descriptor only when a border is requested.
    let block = if !family.common() && family.owner() == ItemKind::Rectangle {
        let first = fields
            .keys()
            .position(|&id| id == PropertyId::BACKGROUND)
            .ok_or("missing rectangle background")?;
        let bg = fields
            .remove(&PropertyId::BACKGROUND)
            .ok_or("missing rectangle background")?;
        writeln!(
            out,
            "inline_field! {{ RectangleProperties, RectangleStyle, {first}, Id::BACKGROUND, {}: {} = {}, set_background({}) {} }}",
            bg.name,
            bg.ty,
            bg.initial,
            bg.input,
            fields::writers(groups, family, PropertyId::BACKGROUND)?
        )?;
        "RectangleStyle".to_owned()
    } else {
        name.to_owned()
    };
    writeln!(out, "property_block! {{ {block} for {name}")?;
    let mut constants = String::new();
    let mut declarations = String::new();
    if family.common() {
        writeln!(declarations, "geometry: Geometry = Geometry::EMPTY,")?;
    }
    let mut specs = String::new();
    let mut comparison = String::new();
    let mut additional = String::new();
    for (index, (id, f)) in fields.iter().enumerate() {
        let group = if family.common()
            && matches!(
                *id,
                PropertyId::WIDTH | PropertyId::HEIGHT | PropertyId::X | PropertyId::Y
            ) {
            "geometry."
        } else {
            ""
        };
        let key = if let Some(ident) = id.symbol() {
            writeln!(constants, "Id::{ident} => {index},")?;
            format!("Some(Id::{ident})")
        } else {
            // No process-local numeric PropertyId enters generated code.
            writeln!(additional, "({index}, {:?}),", id.name())?;
            format!("Self::additional({index})")
        };
        if family.common() {
            let path = format!("{group}{}", f.name);
            writeln!(
                comparison,
                "if self.{path} != other.{path} {{ changed |= 1 << {index}; }}"
            )?;
        }
        if group.is_empty() {
            writeln!(declarations, "{}: {} = {},", f.name, f.ty, f.initial)?;
        }
        writeln!(
            specs,
            "{index} => [{}{}] set_{}({}) {} = {key},",
            f.name,
            if group.is_empty() { "" } else { " geometry" },
            identifier(id.name()),
            f.input,
            fields::writers(groups, family, *id)?
        )?;
    }
    writeln!(
        out,
        "fields {{ {declarations} }} access {{ {specs} }} known {{ {constants} }} extra {{ {additional} }} }}"
    )?;
    if family.common() {
        writeln!(
            out,
            "impl CommonProperties {{
            #[inline]
            pub(super) fn difference_mask(&self,other:&Self)->u64 {{
                let mut changed=u64::from(self.present ^ other.present);
                {comparison}
                changed
            }}
        }}"
        )?;
    }
    Ok(())
}
