use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, html};
use std::fmt::Write;
use xrack_ir::{
    builtin_schema::{self, EventParameters, PropertyType},
    semantic::visual_template_inputs,
};
use xrack_syntax::ast::Type;

const TEMPLATE: &str = include_str!("reference-template.html");
const GUIDES: [(&str, &str, &str); 6] = [
    ("scene3d", "3D scenes", include_str!("../docs/scene3d.md")),
    (
        "language",
        ".xr language",
        include_str!("../docs/language.md"),
    ),
    (
        "controls-guide",
        "Controls guide",
        include_str!("../docs/controls.md"),
    ),
    (
        "models",
        "Lists, tables, and trees",
        include_str!("../docs/models.md"),
    ),
    (
        "desktop",
        "Desktop applications",
        include_str!("../docs/desktop.md"),
    ),
    (
        "editor",
        "VS Code and preview",
        include_str!("../docs/editor.md"),
    ),
];

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn shadow_options(rendered: &mut String) -> std::fmt::Result {
    use xrack_syntax::builtins::{
        SCENE_SHADOW_FILTERS, SCENE_SHADOW_PRECISIONS, SCENE_SHADOW_SAMPLING,
    };
    for (property, choices) in [
        ("shadow-filter", SCENE_SHADOW_FILTERS),
        ("shadow-sampling", SCENE_SHADOW_SAMPLING),
        ("shadow-map-precision", SCENE_SHADOW_PRECISIONS),
    ] {
        writeln!(rendered, "<h3><code>{property}</code> values</h3><ul>")?;
        for (value, detail) in choices {
            writeln!(
                rendered,
                "<li><code>&quot;{}&quot;</code> — {}</li>",
                escape(value),
                escape(detail)
            )?;
        }
        rendered.push_str("</ul>");
    }
    Ok(())
}

fn controls() -> Result<String, Box<dyn std::error::Error>> {
    let mut items: Vec<_> = builtin_schema::all().collect();
    items.sort_by_key(|spec| spec.kind.name());
    let mut rendered = String::from("<div class=\"control-list\">\n");
    for spec in items {
        let kind = spec.kind.name();
        let name = escape(kind);
        writeln!(
            rendered,
            "<details class=\"control\" id=\"api-{name}\"><summary><code>{name}</code></summary><div class=\"control-body\"><pre><code>{name} {{ … }}</code></pre>"
        )?;
        if matches!(
            kind,
            "SceneView3D" | "MeshLoader3D" | "Loader3D" | "Repeater3D"
        ) {
            rendered
                .push_str("<p><a href=\"#scene3d\">3D scene guide and runnable examples</a></p>");
        }
        if matches!(kind, "SceneView3D" | "Light3D") {
            if kind == "SceneView3D" {
                rendered.push_str(
                    "<p>Set these options on individual records in <code>lights</code>.</p>",
                );
            }
            shadow_options(&mut rendered)?;
        }
        let strings = builtin_schema::ItemContext::with_model(builtin_schema::ChoiceModel::Strings);
        if !spec.properties.is_empty() {
            rendered.push_str("<h3>Properties</h3><table><thead><tr><th scope=\"col\">Name</th><th scope=\"col\">Type</th></tr></thead><tbody>");
            for info in &spec.properties {
                let property = info.name();
                let ty = &info.ty;
                writeln!(
                    rendered,
                    "<tr><td><code>{}</code>{}</td><td><code>{}</code></td></tr>",
                    escape(property),
                    if info.access.bindable {
                        ""
                    } else {
                        " (read-only)"
                    },
                    if matches!(info.type_rule, PropertyType::Target(_)) {
                        info.type_label(None)
                    } else if info.type_rule == PropertyType::ChoiceModel {
                        "[string] or a record list".into()
                    } else if info.type_rule == PropertyType::ValueRole {
                        if strings.permits_binding(spec.kind, property) {
                            "string or the type of the model value-role".into()
                        } else {
                            "type of the value-role in a record model".into()
                        }
                    } else if info.type_rule == PropertyType::SceneModel {
                        info.type_label(None)
                    } else if kind == "SceneView3D" && matches!(ty, Type::RecordList(_)) {
                        "record list matching the required fields".into()
                    } else if kind == "SceneView3D" && matches!(ty, Type::Record(_)) {
                        "record matching the required fields".into()
                    } else if kind == "RigidBody3D" && property == "inertia-matrix" {
                        "record containing column vectors".into()
                    } else if property == "physics-material" {
                        "physics material record".into()
                    } else if property == "game-actions" {
                        "record list with string fields action and key".into()
                    } else if *ty == Type::StringList {
                        "[string]".into()
                    } else {
                        escape(&ty.name())
                    }
                )?;
            }
            rendered.push_str("</tbody></table>");
            let conditional_reads = spec
                .properties
                .iter()
                .filter(|property| {
                    property.access.readable.is_some()
                        && !strings.permits_read(spec.kind, property.name())
                })
                .map(|p| format!("<code>{}</code>", escape(p.name())))
                .collect::<Vec<_>>();
            if !conditional_reads.is_empty() {
                writeln!(
                    rendered,
                    "<p>Reading {} requires a record model.</p>",
                    conditional_reads.join(", ")
                )?;
            }
        }
        if let Some(parameters) = visual_template_inputs(kind) {
            rendered.push_str("<h3>Template parameters</h3><ul>");
            for (name, ty) in parameters {
                write!(
                    rendered,
                    "<li><code>{}</code> · {}</li>",
                    escape(name),
                    escape(&ty.name())
                )?;
            }
            if matches!(kind, "ComboOption" | "TumblerOption" | "PathViewOption") {
                rendered.push_str(
                    "<li><code>option-data</code> · determined by the model item type</li>",
                );
            }
            rendered.push_str("</ul>");
        }
        if !spec.events.is_empty() {
            rendered.push_str("<h3>Callbacks</h3><ul>");
            for event in &spec.events {
                let signature = match event.parameters {
                    EventParameters::Fixed(types) => event.signature(types),
                    EventParameters::ChoiceValue => {
                        format!(
                            "{}(value: type of the value-role in a record model)",
                            event.name
                        )
                    }
                    EventParameters::SceneDelegate => format!(
                        "{}(index: int, item: delegate component handle)",
                        event.name
                    ),
                };
                writeln!(rendered, "<li><code>{}</code></li>", escape(&signature))?;
            }
            rendered.push_str("</ul>");
        }
        if !spec.methods.is_empty() {
            rendered.push_str("<h3>Methods</h3><ul>");
            for method in &spec.methods {
                writeln!(
                    rendered,
                    "<li><code>{}</code>{}</li>",
                    escape(&method.signature.signature()),
                    if method.handler_only {
                        " (handler only)"
                    } else {
                        ""
                    }
                )?;
            }
            rendered.push_str("</ul>");
        }
        rendered.push_str("</div></details>\n");
    }
    language_objects(&mut rendered)?;
    material_and_grid_reference(&mut rendered)?;
    game_modules(&mut rendered)?;
    rendered.push_str("</div>");
    Ok(rendered)
}

fn material_and_grid_reference(rendered: &mut String) -> std::fmt::Result {
    use xrack_syntax::{builtins::SCENE_MATERIAL_FIELDS, native::CATALOG};
    rendered.push_str(r#"<details class="control" id="api-meshmaterial3d"><summary><code>Scene3D.material</code> and <code>meshmaterial3d</code></summary><div class="control-body"><h3>Material record fields</h3><ul>"#);
    for (name, ty) in SCENE_MATERIAL_FIELDS {
        writeln!(
            rendered,
            "<li><code>{}: {}</code></li>",
            escape(name),
            escape(&spelling(ty))
        )?;
    }
    rendered.push_str("</ul><h3>Read-only snapshot fields</h3><ul>");
    for name in Type::MeshMaterial3D.builtin_fields() {
        if let Some(ty) = Type::MeshMaterial3D
            .builtin_field(name)
            .map(|field| field.ty)
        {
            writeln!(
                rendered,
                "<li><code>{}: {}</code></li>",
                escape(name),
                escape(&spelling(&ty))
            )?;
        }
    }
    rendered.push_str(r##"</ul><a href="#controls-guide">Material examples</a></div></details>
<details class="control" id="api-Native-grid"><summary><code>Native</code> grid operations</summary><div class="control-body"><ul>"##);
    for op in CATALOG.iter().filter(|op| op.module == "grid") {
        let function = &op.declaration;
        writeln!(
            rendered,
            "<li><code>{}</code> — {}</li>",
            escape(&function.signature()),
            escape(function.documentation)
        )?;
    }
    rendered.push_str(
        r##"</ul><a href="#controls-guide">Tile lighting and visibility</a></div></details>"##,
    );
    Ok(())
}

fn spelling(ty: &Type) -> String {
    match ty {
        Type::Record(name) => name.to_string(),
        Type::RecordList(name) => format!("[{name}]"),
        _ => ty.name().into_owned(),
    }
}

fn public_members(
    component: &xrack_syntax::ast::Component,
) -> Result<Vec<String>, std::fmt::Error> {
    use xrack_syntax::ast::Member;
    let mut api = Vec::new();
    for member in &component.members {
        match member {
            Member::Property(property) if property.visibility != "private" => {
                api.push(format!(
                    "{} {}: {}",
                    property.visibility,
                    property.name,
                    spelling(&property.ty)
                ));
            }
            Member::Callback(callback) if !callback.private && callback.observation.is_none() => {
                let params = callback
                    .parameters
                    .iter()
                    .map(|param| format!("{}: {}", param.name, spelling(&param.ty)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut signature = format!("{}({params})", callback.name);
                if let Some(ty) = &callback.return_type {
                    write!(signature, " -> {}", spelling(ty))?;
                }
                api.push(signature);
            }
            _ => {}
        }
    }
    Ok(api)
}

// Use the same parsed public declarations as the editor. A game module is
// importable, so every entry includes the import that makes its name visible.
fn game_modules(rendered: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    macro_rules! module_source {
        ($file:literal) => {
            ($file, include_str!(concat!("../crates/xrack/ui/", $file)))
        };
    }
    let mut entries = Vec::new();
    for (file, source) in [
        module_source!("animation3d.xr"),
        module_source!("animation_timeline.xr"),
        module_source!("foot_ik.xr"),
        module_source!("foot_plant.xr"),
        module_source!("biped_gait.xr"),
        module_source!("game2d.xr"),
        module_source!("game_viewport2d.xr"),
        module_source!("effects.xr"),
        module_source!("lighting2d.xr"),
        module_source!("skeleton2d.xr"),
        module_source!("tile_lighting.xr"),
        module_source!("two_bone_ik.xr"),
    ] {
        let module = xrack_parser::parse(source).map_err(|errors| format!("{file}: {errors:?}"))?;
        for component in module.components.iter().filter(|c| c.exported) {
            let kind = if component.global {
                "Global"
            } else {
                "Component"
            };
            entries.push((
                component.name.clone(),
                kind,
                file,
                public_members(component)?,
            ));
        }
        for record in module.records.into_iter().filter(|r| r.exported) {
            if !record.variants.is_empty() {
                let variants = record
                    .variants
                    .iter()
                    .map(|v| {
                        use xrack_syntax::ast::EnumShape;
                        let name = format!("{}::{}", record.name, v.name);
                        match v.shape {
                            EnumShape::Unit => name,
                            EnumShape::Tuple => {
                                let args =
                                    v.fields.iter().map(|f| spelling(&f.ty)).collect::<Vec<_>>();
                                format!("{name}({})", args.join(", "))
                            }
                            EnumShape::Named => {
                                let args = v
                                    .fields
                                    .iter()
                                    .map(|f| format!("{}: {}", f.name, spelling(&f.ty)))
                                    .collect::<Vec<_>>();
                                format!("{name} {{ {} }}", args.join(", "))
                            }
                        }
                    })
                    .collect();
                entries.push((record.name, "Enum", file, variants));
                continue;
            }
            let fields = record
                .fields
                .into_iter()
                .map(|field| format!("{}: {}", field.name, spelling(&field.ty)))
                .collect();
            entries.push((record.name, "Record", file, fields));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, kind, file, api) in entries {
        let name = escape(&name);
        writeln!(
            rendered,
            r#"<details class="control" id="sdk-{name}"><summary><code>{name}</code></summary><div class="control-body"><p>{kind} from <code>{file}</code></p><pre><code>import {{ {name} }} from "xrack/ui/{file}";</code></pre><ul>"#
        )?;
        for signature in api {
            writeln!(rendered, "<li><code>{}</code></li>", escape(&signature))?;
        }
        writeln!(
            rendered,
            r##"</ul><a href="https://github.com/smallsunsun1/xrack/blob/main/crates/xrack/ui/{file}">Module source</a> · <a href="#controls-guide">Controls guide</a></div></details>"##
        )?;
    }
    Ok(())
}

fn language_objects(rendered: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let library = xrack_parser::collection_library().map_err(|errors| format!("{errors:?}"))?;
    let mut entries = vec![(
        "Object",
        vec![
            "component Store inherits Object".to_owned(),
            "mounted".into(),
            "activated".into(),
            "unmounted".into(),
            "changed property(old, new)".into(),
        ],
    )];
    entries.push((
        "signal",
        vec![
            "signal damaged(amount: int);".into(),
            "root.damaged.emit(amount);".into(),
            "on player.damaged(amount) => { ... }".into(),
            "player.damaged().connect(slot)".into(),
        ],
    ));
    for component in &library.components {
        let api = public_members(component)?;
        entries.push((&component.name, api));
    }
    entries.push((
        "Model",
        xrack_syntax::builtins::MODEL_LAMBDAS
            .iter()
            .map(|method| format!("Model.{}", method.signature()))
            .collect(),
    ));
    for (name, signatures) in entries {
        let id = escape(name.split('<').next().unwrap_or(name));
        writeln!(
            rendered,
            "<details class=\"control\" id=\"api-{id}\"><summary><code>{}</code></summary><div class=\"control-body\"><ul>",
            escape(name)
        )?;
        for signature in signatures {
            writeln!(rendered, "<li><code>{}</code></li>", escape(&signature))?;
        }
        rendered.push_str(
            "</ul><a href=\"#language\">Language guide and examples</a></div></details>\n",
        );
    }
    Ok(())
}

fn resolve_link(url: CowStr<'_>) -> CowStr<'_> {
    let site = match url.as_ref() {
        "../README.md" => Some("./"),
        "language.md" => Some("#language"),
        "controls.md" => Some("#controls-guide"),
        "models.md" => Some("#models"),
        "scene3d.md" => Some("#scene3d"),
        "desktop.md" => Some("#desktop"),
        "editor.md" => Some("#editor"),
        _ => None,
    };
    if let Some(site) = site {
        return CowStr::Borrowed(site);
    }
    if let Some(path) = url.strip_prefix("../") {
        let view = if path.ends_with('/') { "tree" } else { "blob" };
        return format!("https://github.com/smallsunsun1/xrack/{view}/main/{path}").into();
    }
    if let Some(path) = url.strip_prefix("./") {
        return format!("https://github.com/smallsunsun1/xrack/blob/main/docs/{path}").into();
    }
    if url
        .split('#')
        .next()
        .is_some_and(|path| path.ends_with(".md"))
        && !url.contains("://")
    {
        return format!("https://github.com/smallsunsun1/xrack/blob/main/docs/{url}").into();
    }
    url
}

fn guides() -> Result<String, std::fmt::Error> {
    let mut rendered = String::new();
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (id, title, markdown) in GUIDES {
        writeln!(
            rendered,
            "<article id=\"{id}\" class=\"guide\"><h2>{title}</h2>"
        )?;
        let body = markdown.split_once('\n').map_or(markdown, |(_, body)| body);
        let events = Parser::new_ext(body, options).map(|event| match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Link {
                link_type,
                dest_url: resolve_link(dest_url),
                title,
                id,
            }),
            other => other,
        });
        html::push_html(&mut rendered, events);
        rendered.push_str("</article>\n");
    }
    Ok(rendered)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    print!(
        "{}",
        TEMPLATE
            .replace("<!-- XRACK_CONTROLS -->", &controls()?)
            .replace("<!-- XRACK_GUIDES -->", &guides()?)
    );
    Ok(())
}
