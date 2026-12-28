//! Ahead-of-time Rust bindings for the SDK. Only selected roots and the
//! transitive closure of their imports enter the generated Rust module.
use crate::{CompilerError, ast, codegen, ir::modules, parse};
use proc_macro2::{Group, Ident, Spacing, TokenStream, TokenTree};
use quote::quote;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[doc(hidden)]
pub fn use_facade_runtime(tokens: TokenStream) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    let mut result = TokenStream::new();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Group(group) => {
                let mut rewritten =
                    Group::new(group.delimiter(), use_facade_runtime(group.stream()));
                rewritten.set_span(group.span());
                result.extend([TokenTree::Group(rewritten)]);
            }
            TokenTree::Punct(first)
                if first.as_char() == ':' && first.spacing() == Spacing::Joint =>
            {
                let second = tokens.next_if(|next| {
                    matches!(next, TokenTree::Punct(punctuation) if punctuation.as_char() == ':')
                });
                if let Some(second) = second {
                    if let Some(TokenTree::Ident(runtime)) = tokens.next_if(
                        |next| matches!(next, TokenTree::Ident(name) if name == "xrack_runtime" || name == "xrack_preview" || name == "xrack_assets"),
                    ) {
                        result.extend([TokenTree::Ident(Ident::new(
                            if runtime == "xrack_runtime" { "__xrack_runtime" } else if runtime == "xrack_assets" { "__xrack_assets" } else { "__xrack_live" },
                            runtime.span(),
                        ))]);
                    } else {
                        result.extend([TokenTree::Punct(first), second]);
                    }
                } else {
                    result.extend([TokenTree::Punct(first)]);
                }
            }
            other => result.extend([other]),
        }
    }
    result
}

struct Library {
    documents: BTreeMap<PathBuf, ast::Document>,
    exports: BTreeMap<String, String>,
}

impl Library {
    fn read(root: &Path) -> Result<Self, CompilerError> {
        let io = |source| CompilerError::Io {
            path: root.into(),
            source,
        };
        let mut documents = BTreeMap::new();
        let mut exports = BTreeMap::new();
        let mut paths = fs::read_dir(root)
            .map_err(io)?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(io)?;
        paths.sort();
        for file in paths {
            if file.extension().is_none_or(|ext| ext != "xr") {
                continue;
            }
            let filename = file
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| CompilerError::Resources("widget file name must be UTF-8".into()))?;
            let text = fs::read_to_string(&file).map_err(|source| CompilerError::Io {
                path: file.clone(),
                source,
            })?;
            let doc = parse(&text).map_err(|errors| modules::ModuleError::syntax(&file, errors))?;
            for component in doc.components.iter().filter(|c| c.exported) {
                if let Some(other) = exports.insert(component.name.clone(), filename.to_owned()) {
                    return Err(CompilerError::Resources(format!(
                        "duplicate widget {} in {other} and {filename}",
                        component.name
                    )));
                }
            }
            documents.insert(modules::normalize_source_path(&file), doc);
        }
        Ok(Self { documents, exports })
    }

    fn resolve(&self, root: &Path, names: &[String]) -> Result<ast::Document, CompilerError> {
        if names.is_empty() {
            return Err(CompilerError::Resources(
                "select at least one widget with --rust-component".into(),
            ));
        }
        let mut imports = BTreeMap::<&str, Vec<ast::ImportName>>::new();
        let mut requested = BTreeSet::new();
        for name in names {
            if !requested.insert(name.as_str()) {
                return Err(CompilerError::Resources(format!(
                    "duplicate widget {name:?}"
                )));
            }
            let filename = self.exports.get(name).ok_or_else(|| {
                CompilerError::Resources(format!(
                    "unknown SDK widget {name:?}. List available names with --emit widget-catalog"
                ))
            })?;
            imports.entry(filename).or_default().push(ast::ImportName {
                name: name.clone(),
                alias: None,
            });
        }
        // A minimal host provides an independent context for standalone globals.
        let mut entry = parse("export component XrackWidgetGlobals inherits Rectangle {}")
            .map_err(|diagnostics| CompilerError::Diagnostics {
                filename: "widgets".into(),
                diagnostics,
            })?;
        for (path, names) in imports {
            entry.imports.push(ast::Import {
                path: serde_json::to_string(path)?,
                names,
                span: Default::default(),
            });
        }
        let parsed = self
            .documents
            .iter()
            .map(|(path, doc)| (path.clone(), doc))
            .collect();
        let mut doc =
            modules::resolve_widget_library(entry, &root.join("__xr_widget_entry.xr"), &parsed)?;
        let mut roots = vec![];
        let mut global = false;
        for c in &mut doc.components {
            if c.name == "XrackWidgetGlobals" {
                continue;
            }
            c.exported &= requested.contains(c.name.as_str());
            if c.exported {
                if c.global {
                    global = true;
                } else {
                    roots.push(c.name.clone());
                }
            }
        }
        if global {
            roots.push("XrackWidgetGlobals".into());
        }
        crate::select_components(&mut doc, &roots)?;
        Ok(doc)
    }
}

/// Enumerate public SDK names without maintaining a second list of controls.
pub fn catalog(root: &Path) -> Result<BTreeMap<String, String>, CompilerError> {
    Ok(Library::read(root)?.exports)
}

// Place native children inside the same containers as XR slot fills. The
// existing SDK slots all trail their parent's authored children. Appending
// there leaves every compiled input path intact.
fn collect_slots(
    members: &mut [ast::Member],
    parent: Option<&mut Option<String>>,
    slots: &mut Vec<(String, String)>,
) -> Result<(), CompilerError> {
    let mut parent = parent;
    let mut found = false;
    for member in members {
        let name = match member {
            ast::Member::Element(e) => {
                if found {
                    return Err(CompilerError::Resources(
                        "a native slot must follow its container's visual children".into(),
                    ));
                }
                collect_slots(&mut e.members, Some(&mut e.id), slots)?;
                continue;
            }
            ast::Member::Children(_) => String::new(),
            ast::Member::SlotMarker {
                name, arguments, ..
            } if arguments.is_empty() => name.clone(),
            ast::Member::SlotMarker { .. } => {
                return Err(CompilerError::Resources(
                    "a parameterized slot needs a row delegate".into(),
                ));
            }
            _ => continue,
        };
        let id = parent
            .as_deref_mut()
            .map(|id| {
                id.get_or_insert_with(|| format!("xrWidgetSlot{}", slots.len()))
                    .clone()
            })
            .unwrap_or_default();
        slots.push((name, id));
        found = true;
    }
    Ok(())
}

/// Generate a standalone Rust module. At run time the application only needs
/// the xrack facade. No compiler, source loader or interpreter is linked.
pub fn generate(root: &Path, names: &[String]) -> Result<TokenStream, CompilerError> {
    let mut doc = Library::read(root)?.resolve(root, names)?;
    let mut slots = BTreeMap::new();
    for c in &mut doc.components {
        let mut own = vec![];
        collect_slots(&mut c.members, None, &mut own)?;
        if !own.is_empty() {
            slots.insert(c.name.clone(), own);
        }
    }
    // Derived controls inherit slot placement from their base, too.
    let by_name: BTreeMap<_, _> = doc
        .components
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    for c in doc.components.iter().filter(|c| c.exported) {
        let mut base = c.base.as_str();
        let mut seen = BTreeSet::new();
        while let Some(parent) = by_name.get(base) {
            if !seen.insert(base) {
                break;
            }
            if let Some(inherited) = slots.get(base).cloned() {
                slots.entry(c.name.clone()).or_insert(inherited);
                break;
            }
            base = &parent.base;
        }
    }
    let filename = "xrack/ui/widgets.xr";
    let (module, translations) = crate::prepare(&doc, filename, Some(&[]), &BTreeMap::new())?;
    let mut tokens = crate::emit_with_inputs(
        &module,
        filename,
        Some(&[]),
        translations,
        &mut BTreeSet::new(),
    )?;
    tokens.extend(codegen::widget_extensions(&module, &slots).map_err(CompilerError::Codegen)?);
    let tokens = use_facade_runtime(tokens);
    Ok(quote! {
        #[doc(hidden)]
        use ::xrack::runtime as __xrack_runtime;
        #tokens
    })
}
