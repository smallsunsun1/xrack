//! Generate the Rust surface from the very same declarations as the XR compiler.
//! This host tool only needs xrack-syntax. No external program or network access.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::PathBuf,
};
use xrack_syntax::{
    ast::Type,
    builtins::ItemKind,
    item_schema::{Access, EventDecl, EventParameters, EventRoute, PropertyType, fields},
    property::PropertyId,
};

fn ident(name: &str) -> String {
    let s = name.replace('-', "_");
    match s.as_str() {
        "type" | "move" | "loop" | "ref" | "in" | "for" | "match" | "async" | "gen" | "mod"
        | "box" | "use" | "return" | "fn" | "struct" | "enum" | "where" => format!("r#{s}"),
        _ => s,
    }
}

fn native(ty: &Type) -> String {
    match ty {
        Type::Bool => "bool".into(),
        Type::String => "::std::string::String".into(),
        Type::Int => "i64".into(),
        Type::Float => "f64".into(),
        Type::StringList => "::std::vec::Vec<::std::string::String>".into(),
        Type::IntList => "::std::vec::Vec<i64>".into(),
        Type::DateList => "::std::vec::Vec<::xrack_runtime::Date>".into(),
        Type::SceneModel3D => "::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>".into(),
        Type::Record(_) => "::xrack_runtime::RecordValue".into(),
        Type::RecordList(_) => "::xrack_runtime::RecordList".into(),
        Type::PhysicsContact3DList => {
            "::xrack_runtime::VecModel<::xrack_runtime::PhysicsContact3D>".into()
        }
        _ => format!("::xrack_runtime::{}", ty.variant_name()),
    }
}

fn prepared_scene_property(name: &str) -> Option<&'static str> {
    Some(match name {
        "fog-volumes" => "[::xrack_runtime::scene3d::FogVolume3D]",
        "lights" => "::xrack_runtime::scene3d::SceneLightModel",
        "reflection-probes" => "[::xrack_runtime::scene3d::ReflectionProbe]",
        "section-planes" => "::xrack_runtime::scene3d::SectionPlanes",
        "particle-emitters" => "[::xrack_runtime::scene3d::ParticleEmitter]",
        "particle-affectors" => "[::xrack_runtime::scene3d::ParticleAffector]",
        "particle-instance-models" => "[::xrack_runtime::scene3d::ParticleInstanceModel]",
        "scene-captures" => "::xrack_runtime::scene3d::effect::Captures",
        "scene-effects" => "::xrack_runtime::scene3d::effect::Chain",
        "preload-textures" => "::xrack_runtime::scene3d::effect::PreloadTextures",
        "material-slots" => "[::xrack_runtime::scene3d::SceneMaterialBinding]",
        "animation-layers" => "[::xrack_runtime::scene3d::MeshAnimationLayer]",
        "animation-node-overrides" => "[::xrack_runtime::scene3d::MeshAnimationNodeOverride]",
        "imported-camera-overrides" => "[::xrack_runtime::scene3d::ImportedCameraOverride]",
        "imported-light-overrides" => "[::xrack_runtime::scene3d::ImportedLightOverride]",
        _ => return None,
    })
}

fn property(
    inputs: &mut BTreeSet<String>,
    out: &mut String,
    kind: ItemKind,
    field: &str,
    p: &xrack_syntax::item_schema::PropertyDecl,
) -> std::fmt::Result {
    let ty = if p.rule == PropertyType::SceneModel {
        Type::SceneModel3D
    } else {
        p.ty()
    };
    let name = p.name;
    let method = ident(name);
    if name == "initial-focus" {
        return writeln!(
            out,
            "pub fn {method}(mut self, handle:&::xrack_runtime::FocusHandle) -> Self {{ self.element.node.set_initial_focus(handle); self }}"
        );
    }
    let native = native(&ty);
    // Record-backed XR inputs have prepared, shared runtime representations.
    // Rust callers can supply them directly without serializing a record list.
    let prepared;
    let live_list = name == "model"
        && (kind == ItemKind::StandardListView
            || kind.behavior() == xrack_syntax::item_schema::ControlBehavior::WheelSelection);
    let (arg, writer, convert) = if live_list {
        (
            "::xrack_runtime::VecModel<::std::string::String>",
            "|m| ::xrack_runtime::PropertyValue::StringModel(::std::rc::Rc::new(m))",
            true,
        )
    } else if matches!(ty, Type::Record(_) | Type::RecordList(_))
        && let Some(inner) = prepared_scene_property(name)
    {
        prepared = format!("::std::sync::Arc<{inner}>");
        (
            prepared.as_str(),
            "::xrack_runtime::PropertyValue::from",
            true,
        )
    } else {
        match &ty {
            Type::String => (
                native.as_str(),
                "::xrack_runtime::PropertyValue::from",
                true,
            ),
            Type::RecordList(_) if name == "skin-joints" => (
                "::std::sync::Arc<[::xrack_runtime::scene3d::SceneSkinJoint]>",
                "|v| ::xrack_runtime::PropertyValue::from(Some(v))",
                true,
            ),
            Type::RecordList(_) if name == "emission-track" => (
                "::xrack_runtime::scene3d::ParticleEmissionTrack",
                "|v| ::xrack_runtime::PropertyValue::from(Some(v))",
                false,
            ),
            Type::RecordList(_) if name == "path-points" => (
                "::xrack_runtime::scene3d::ScenePathPoints",
                "::xrack_runtime::PropertyValue::from",
                false,
            ),
            Type::Record(_) if name == "random-instances" => (
                "::xrack_runtime::scene3d::SceneRandomInstances",
                "|v| ::xrack_runtime::PropertyValue::from(::xrack_runtime::InstanceTable3D::from_random(v))",
                false,
            ),
            Type::Record(_) if name == "render-models" => (
                "::xrack_runtime::scene3d::effect::CaptureModels",
                "::xrack_runtime::PropertyValue::from",
                false,
            ),
            Type::Record(_) if name == "material" => (
                "::std::sync::Arc<::xrack_runtime::scene3d::SceneMaterial>",
                "|v| ::xrack_runtime::PropertyValue::from(Some(v))",
                false,
            ),
            Type::Record(_) if name == "geometry" => (
                "::xrack_runtime::scene3d::SpatialGeometry",
                "|v| ::xrack_runtime::PropertyValue::from(Some(v))",
                false,
            ),
            _ => (
                native.as_str(),
                "::xrack_runtime::PropertyValue::from",
                false,
            ),
        }
    };
    inputs.insert(if ty == Type::Brush {
        format!("property_input!({arg}, IntoBrush, IntoBrush::into_brush);")
    } else if convert {
        format!("property_input!({arg}, Into<{arg}>, Into::into);")
    } else {
        format!("property_input!({arg});")
    });
    let body = if p.typed_scene_input() && !live_list {
        format!("self.bind_field({field},value)")
    } else {
        format!("self.set({field}.key(),value,{writer})")
    };
    writeln!(
        out,
        "pub fn {method}(self, value: impl IntoBinding<{arg}>) -> Self {{ {body} }}"
    )?;
    // Generate links only for writes delivered by the Rust input adapter.
    if p.access == Access::TwoWay
        && matches!(
            name,
            "checked"
                | "check-state"
                | "text"
                | "value"
                | "open"
                | "edit-text"
                | "lower-value"
                | "upper-value"
                | "current-index"
                | "current-value"
                | "styled-content"
                | "date"
                | "display-month"
                | "time"
                | "open-side"
                | "expanded"
                | "running"
                | "position"
        )
        && matches!(
            ty,
            Type::Bool
                | Type::Int
                | Type::Float
                | Type::String
                | Type::CheckState
                | Type::StyledText
                | Type::Date
                | Type::Time
                | Type::SwipeSide
        )
    {
        writeln!(out, "pub fn link_{method}(self, state: &State<{native}>) -> Self {{
            self.{method}(state).link({name:?},state,|v| match v {{ Value::{ty:?}(x) => Some(x), _ => None }})
        }}")?;
    }
    Ok(())
}

fn event(out: &mut String, e: &EventDecl) -> std::fmt::Result {
    let EventParameters::Fixed(args) = &e.parameters else {
        return Ok(());
    };
    if e.route == EventRoute::Internal {
        return Ok(());
    }
    let name = e.name;
    if !args.is_empty()
        && !matches!(e.route, EventRoute::Area | EventRoute::Spatial)
        && !matches!(
            name,
            "key-pressed"
                | "key-released"
                | "capture-key-pressed"
                | "capture-key-released"
                | "pointer-event"
                | "scroll-event"
                | "focus-gained"
                | "focus-lost"
                | "focus-within-changed"
                | "focus-changed-event"
                | "application-state-changed"
                | "gamepad-changed"
                | "edited"
                | "styled-edited"
                | "month-changed"
                | "activated"
                | "full-swiped"
                | "accepted"
                | "editing-finished"
                | "toggled"
                | "changed"
                | "check-state-changed"
                | "released"
                | "expanded-changed"
                | "wheel"
                | "tab-reselected"
                | "drag-finished"
                | "entered"
                | "dropped"
                | "files-entered"
                | "files-dropped"
                | "files-failed"
                | "position-changed"
                | "step"
                | "triggered"
                | "selected"
                | "search-triggered"
                | "hit-test"
        )
    {
        return Ok(());
    }
    if args
        .iter()
        .any(|t| matches!(t, Type::Record(_) | Type::RecordList(_)))
    {
        return Ok(());
    }
    let method = ident(name);
    let types = args
        .iter()
        .map(|t| {
            if *t == Type::StringList {
                "::xrack_runtime::VecModel<::std::string::String>".into()
            } else {
                native(t)
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let pattern = args
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if *t == Type::StringList {
                format!("Value::StringModel(p{i})")
            } else {
                format!("Value::{t:?}(p{i})")
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let params = args
        .iter()
        .enumerate()
        .map(|(i, ty)| match ty {
            Type::String
            | Type::StringList
            | Type::StyledText
            | Type::Font
            | Type::KeyEvent
            | Type::PhysicsContact3DList => format!("p{i}.clone()"),
            _ => format!("*p{i}"),
        })
        .collect::<Vec<_>>()
        .join(",");
    let (ret, call) = match e.result.as_ref() {
        None => ("", format!("callback({params}); true")),
        Some(Type::EventResult) => (
            " -> ::xrack_runtime::EventResult",
            format!("callback({params}) == ::xrack_runtime::EventResult::Accept"),
        ),
        Some(Type::Bool) => (" -> bool", format!("callback({params})")),
        _ => return Ok(()),
    };
    writeln!(
        out,
        "pub fn on_{method}(self, callback: impl Fn({types}){ret} + 'static) -> Self {{
        self.listen({name:?}, move |args| {{
            let [{pattern}] = args else {{ return false; }};
            {call}
        }})
    }}"
    )
}

// An inherent method can be shared when every declaration of that
// method has the same signature and conversion. Equal source is a stricter
// test than equality of Rust types (consider a link or a model projection).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Method {
    Property(&'static str),
    Event(&'static str),
}

#[derive(Default)]
struct Methods(BTreeMap<Method, BTreeMap<String, Vec<ItemKind>>>);

impl Methods {
    fn add(&mut self, kind: ItemKind, method: Method, source: String) {
        if !source.is_empty() {
            self.0
                .entry(method)
                .or_default()
                .entry(source)
                .or_default()
                .push(kind);
        }
    }

    fn emit(self, out: &mut String) -> std::fmt::Result {
        let mut by_owner = BTreeMap::<Vec<ItemKind>, String>::new();
        for signatures in self.0.into_values() {
            let share = signatures.len() == 1;
            for (code, mut kinds) in signatures {
                kinds.sort_unstable();
                if share {
                    by_owner.entry(kinds).or_default().push_str(&code);
                } else {
                    // Distinct inherent impl bounds can overlap in Rust.
                    // Keep conflicting names such as value on concrete types.
                    for kind in kinds {
                        by_owner.entry(vec![kind]).or_default().push_str(&code);
                    }
                }
            }
        }
        let mut groups = String::new();
        for (i, (kinds, methods)) in by_owner.into_iter().enumerate() {
            if let [kind] = kinds.as_slice() {
                writeln!(out, "impl Widget<kinds::{kind}>{{ {methods} }}")?;
            } else {
                writeln!(groups, "pub trait Group{i}:super::Kind{{}}")?;
                for kind in kinds {
                    writeln!(groups, "impl Group{i} for super::kinds::{kind}{{}}")?;
                }
                writeln!(out, "impl<K:receivers::Group{i}> Widget<K>{{ {methods} }}")?;
            }
        }
        writeln!(out, "#[doc(hidden)] mod receivers{{ {groups} }}")
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    let mut out = String::new();
    let mut count = 0;
    let mut setters = 0;
    let mut inputs = BTreeSet::new();
    let mut methods = Methods::default();
    for group in fields::groups() {
        let module = fields::module_name(group.owners[0]);
        for field in group.fields {
            if !field.bindable() || !field.is_visual_binding() {
                continue;
            }
            let id = PropertyId::parse(field.name).ok_or(field.name)?;
            let constant = fields::field_name(id);
            let key = format!("::xrack_runtime::fields::{module}::{constant}");
            for &kind in &group.owners {
                let mut code = String::new();
                property(&mut inputs, &mut code, kind, &key, field)?;
                methods.add(kind, Method::Property(field.name), code);
                setters += 1;
            }
        }
    }
    for kind in ItemKind::language_items() {
        writeln!(out, "pub type {kind} = Widget<kinds::{kind}>;")?;
        for e in kind.declaration().events {
            let mut code = String::new();
            event(&mut code, e)?;
            methods.add(kind, Method::Event(e.name), code);
        }
        count += 1;
    }
    methods.emit(&mut out)?;
    writeln!(
        out,
        "pub const WIDGET_COUNT: usize = {count}; pub const SETTER_COUNT: usize = {setters};"
    )?;
    writeln!(out, "#[doc(hidden)] pub mod kinds {{")?;
    for kind in ItemKind::language_items() {
        let ty = kind.name();
        let (scene, app) =
            xrack_syntax::builtins::scene_element(kind.delegate_base().unwrap_or(kind));
        let scene = scene.name();
        let delegate = kind.delegate_base().is_some();
        let viewport = kind
            .declaration()
            .has(xrack_syntax::item_schema::Capability::Viewport);
        let focus = kind
            .declaration()
            .has(xrack_syntax::item_schema::Capability::Focusable);
        writeln!(
            out,
            "pub enum {ty} {{}} impl super::Kind for {ty} {{
            const KIND: ::xrack_runtime::ItemKind = ::xrack_runtime::ItemKind::{scene};
            const APPLICATION: bool = {app};
            const FOCUS: bool = {focus};
            const VIEWPORT: bool = {viewport};
            const DELEGATE: bool = {delegate};
        }}"
        )?;
    }
    writeln!(out, "}}")?;
    let dest = PathBuf::from(env::var("OUT_DIR")?).join("widgets.rs");
    fs::write(
        dest.with_file_name("inputs.rs"),
        inputs.into_iter().collect::<Vec<_>>().join("\n"),
    )?;
    fs::write(dest, out)?;
    Ok(())
}
