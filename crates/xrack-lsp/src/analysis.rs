use crate::{completion::Workspace, effect_diagnostics};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use xrack_ir::{
    FrontendSession, SourceContext,
    modules::{ModuleError, normalize_source_path},
};
use xrack_parser::ast::{Diagnostic, DiagnosticKind, Span};

#[derive(Default)]
pub(crate) struct Analysis {
    frontend: FrontendSession,
    pub(crate) diagnostics: BTreeMap<String, Vec<Value>>,
    pub(crate) symbols: Vec<Value>,
    pub(crate) inputs: BTreeMap<PathBuf, Span>,
    pub(crate) shaders: effect_diagnostics::Shaders,
}

#[cfg(test)]
pub(crate) fn analyze(uri: &str, text: &str, workspace: Option<&Workspace<'_>>) -> Analysis {
    reanalyze(uri, text, workspace, Analysis::default())
}

pub(crate) fn reanalyze(
    uri: &str,
    text: &str,
    workspace: Option<&Workspace<'_>>,
    previous: Analysis,
) -> Analysis {
    let Analysis {
        mut frontend,
        shaders: previous_shaders,
        ..
    } = previous;
    let source = Source::new(text);
    let (path, context) = match workspace {
        Some(w) => (w.entry.as_path(), SourceContext::Editor(w.buffers())),
        None => (
            Path::new(uri),
            SourceContext::Standalone {
                import_error: "save the document to resolve relative imports",
            },
        ),
    };
    let mut first_import = None;
    let mut symbols = Vec::new();
    let resolved = frontend.resolve_with(text, path, context, |document| {
        first_import = document.imports.first().map(|import| import.span);
        symbols = document
            .components
            .iter()
            .map(|component| {
                let declaration = source.offset(component.span);
                let name = source.name_offset(declaration, component.exported);
                let range = if source.text[name..].starts_with(&component.name) {
                    source.range(name, name + component.name.len())
                } else {
                    source.range(declaration, declaration)
                };
                // A flat SymbolInformation location only needs to cover the declaration name.
                json!({
                    "name": component.name,
                    "kind": 5,
                    "location": { "uri": uri, "range": range },
                })
            })
            .collect();
    });
    let xrack_ir::SourceDependencies { inputs, files } = frontend.take_dependencies();
    let mut analysis = Analysis {
        frontend,
        symbols,
        inputs,
        ..Analysis::default()
    };
    let document = match resolved {
        Ok(doc) => doc,
        Err(ModuleError::Diagnostics {
            filename,
            diagnostics,
            syntax,
        }) => {
            let phase = if syntax { "syntax" } else { "semantic" };
            if let Some(workspace) = workspace {
                let file = normalize_source_path(Path::new(&filename));
                let import = analysis.inputs.get(&file).copied();
                for error in diagnostics {
                    analysis.report(uri, &source, workspace, &file, error, phase, import);
                }
            } else {
                analysis
                    .diagnostics
                    .insert(uri.into(), source.diagnostics(diagnostics, phase));
            }
            return analysis;
        }
        Err(ModuleError::Io {
            path,
            source: error,
        }) => {
            let diagnostic = Diagnostic::new(first_import.unwrap_or_default(), error.to_string());
            if let Some(workspace) = workspace {
                analysis.report(
                    uri,
                    &source,
                    workspace,
                    &path,
                    diagnostic,
                    "semantic",
                    first_import,
                );
            } else {
                analysis
                    .diagnostics
                    .insert(uri.into(), source.diagnostics(vec![diagnostic], "semantic"));
            }
            return analysis;
        }
    };
    match analysis.frontend.analyze(&document) {
        Err(errors) => {
            for error in errors {
                if let Some((workspace, file)) =
                    workspace.zip(error.span.source.checked_sub(1).and_then(|i| files.get(i)))
                {
                    let import = analysis.inputs.get(file).copied();
                    analysis.report(uri, &source, workspace, file, error, "semantic", import);
                } else {
                    analysis
                        .diagnostics
                        .entry(uri.into())
                        .or_default()
                        .push(source.diagnostic(error, "semantic"));
                }
            }
        }
        Ok(checked) => {
            let document = checked.syntax();
            if let Some(workspace) = workspace {
                let mut shaders = effect_diagnostics::Scan::new(
                    workspace,
                    &document.records,
                    &files,
                    &previous_shaders,
                );
                for component in checked.components() {
                    shaders.component(component.members());
                }
                analysis.inputs.extend(shaders.inputs);
                analysis.shaders = shaders.shaders;
                for error in shaders.errors {
                    if let Some(file) = error.span.source.checked_sub(1).and_then(|i| files.get(i))
                    {
                        let import = analysis.inputs.get(file).copied();
                        analysis.report(
                            uri,
                            &source,
                            workspace,
                            file,
                            error,
                            "shader-uniform",
                            import,
                        );
                    } else {
                        analysis
                            .diagnostics
                            .entry(uri.into())
                            .or_default()
                            .push(source.diagnostic(error, "shader-uniform"));
                    }
                }
            }
            for warning in xrack_ir::semantic::anchor_size_warnings(document) {
                let file = warning
                    .span
                    .source
                    .checked_sub(1)
                    .and_then(|index| files.get(index));
                if let Some((workspace, file)) = workspace.zip(file)
                    && *file != normalize_source_path(&workspace.entry)
                {
                    if let Some((target, text)) = workspace.uri(file).zip(workspace.load(file)) {
                        analysis
                            .diagnostics
                            .entry(target)
                            .or_default()
                            .push(Source::new(&text).anchor_warning(warning));
                    }
                } else {
                    analysis
                        .diagnostics
                        .entry(uri.into())
                        .or_default()
                        .push(source.anchor_warning(warning));
                }
            }
        }
    }
    if let Some(workspace) = workspace {
        let mut issues = workspace.retarget_diagnostics(text, &source);
        issues.extend(workspace.clip_diagnostics(text));
        if !issues.is_empty() {
            analysis
                .diagnostics
                .entry(uri.into())
                .or_default()
                .extend(issues);
        }
    }
    analysis
}

impl Analysis {
    #[allow(clippy::too_many_arguments)]
    fn report(
        &mut self,
        uri: &str,
        source: &Source<'_>,
        workspace: &Workspace<'_>,
        file: &Path,
        error: Diagnostic,
        phase: &str,
        import: Option<Span>,
    ) {
        let file = normalize_source_path(file);
        if file == normalize_source_path(&workspace.entry) {
            self.diagnostics
                .entry(uri.into())
                .or_default()
                .push(source.diagnostic(error, phase));
        } else if let Some((target, text)) = workspace.uri(&file).zip(workspace.load(&file)) {
            let message = error.message.clone();
            let diagnostic = Source::new(&text).diagnostic(error, phase);
            if let Some(span) = import {
                let mut dependent = source.diagnostic(
                    Diagnostic::new(
                        span,
                        format!(
                            "{}: {message}",
                            file.file_name().unwrap_or_default().to_string_lossy()
                        ),
                    ),
                    "import",
                );
                dependent["relatedInformation"] = json!([{
                    "location": { "uri": target, "range": diagnostic["range"] }, "message": message,
                }]);
                self.diagnostics
                    .entry(uri.into())
                    .or_default()
                    .push(dependent);
            }
            self.diagnostics.entry(target).or_default().push(diagnostic);
        }
    }
}

pub(crate) struct Source<'a> {
    text: &'a str,
    lines: Cow<'a, [usize]>,
}

impl<'a> Source<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            lines: Cow::Owned(Self::line_starts(text)),
        }
    }

    pub(crate) fn line_starts(text: &str) -> Vec<usize> {
        std::iter::once(0)
            .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
            .collect()
    }

    pub(crate) fn with_lines(text: &'a str, lines: &'a [usize]) -> Self {
        Self {
            text,
            lines: Cow::Borrowed(lines),
        }
    }

    pub(crate) fn offset(&self, span: Span) -> usize {
        xrack_syntax::source::byte_offset(self.text, &self.lines, span)
    }

    pub(crate) fn coordinates(&self, offset: usize) -> (usize, usize) {
        let line = self.lines.partition_point(|&start| start <= offset) - 1;
        (
            line,
            self.text[self.lines[line]..offset]
                .trim_end_matches('\r')
                .encode_utf16()
                .count(),
        )
    }

    fn position(&self, offset: usize) -> Value {
        let (line, character) = self.coordinates(offset);
        json!({ "line": line, "character": character })
    }

    pub(crate) fn offset_at(&self, line: usize, character: usize) -> Option<usize> {
        let &start = self.lines.get(line)?;
        let end = self.lines.get(line + 1).copied().unwrap_or(self.text.len());
        let line = self.text[start..end].trim_end_matches(['\r', '\n']);
        let mut column = 0;
        for (offset, ch) in line.char_indices() {
            if column >= character {
                return (column == character).then_some(start + offset);
            }
            column += ch.len_utf16();
        }
        (column == character).then_some(start + line.len())
    }

    pub(crate) fn range(&self, start: usize, end: usize) -> Value {
        json!({ "start": self.position(start), "end": self.position(end) })
    }

    fn diagnostics(&self, errors: Vec<Diagnostic>, phase: &str) -> Vec<Value> {
        errors
            .into_iter()
            .map(|error| self.diagnostic(error, phase))
            .collect()
    }

    fn anchor_warning(&self, warning: Diagnostic) -> Value {
        let mut diagnostic = self.diagnostic(warning, "redundant-anchor-size");
        diagnostic["severity"] = json!(2);
        diagnostic
    }

    fn diagnostic(&self, error: Diagnostic, phase: &str) -> Value {
        let start = self.offset(error.span);
        let rest = &self.text[start..];
        let width = xrack_syntax::source::diagnostic_width(rest, phase == "semantic");
        let mut diagnostic = json!({
            "range": self.range(start, start + width),
            "severity": 1,
            "source": "xrack",
            "code": phase,
            "message": error.message,
        });
        if phase == "semantic" || phase == "redundant-anchor-size" {
            match &error.kind {
                DiagnosticKind::UnknownComponent { name }
                    if self.text.get(start..start + width) == Some(name.as_ref()) =>
                {
                    diagnostic["data"] = json!({"missingComponent":name});
                }
                DiagnosticKind::UnknownProperty { name } => {
                    diagnostic["data"] = json!({"unknownProperty":name})
                }
                DiagnosticKind::TypeMismatch { expected, actual } => {
                    diagnostic["data"] = json!({"expected":expected,"actual":actual})
                }
                DiagnosticKind::RedundantAnchorSize { dimension } => {
                    diagnostic["data"] = json!({"dimension":dimension})
                }
                _ => {}
            }
        }
        diagnostic
    }

    fn name_offset(&self, declaration: usize, exported: bool) -> usize {
        let mut header = &self.text[declaration..];
        if exported {
            header = skip_trivia(header.strip_prefix("export").unwrap_or(header));
        }
        let name = skip_trivia(
            header
                .strip_prefix("component")
                .or_else(|| header.strip_prefix("global"))
                .unwrap_or(header),
        );
        self.text.len() - name.len()
    }
}

fn skip_trivia(mut text: &str) -> &str {
    loop {
        text = text.trim_start_matches([' ', '\t', '\r', '\n', '\u{feff}']);
        if let Some(comment) = text.strip_prefix("//") {
            text = comment.find(['\r', '\n']).map_or("", |end| &comment[end..]);
        } else if let Some(comment) = text.strip_prefix("/*") {
            text = comment.split_once("*/").map_or("", |(_, rest)| rest);
        } else {
            return text;
        }
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::*;

    #[test]
    fn reuse_validates_imports_and_recovers_after_bad_edits() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("main.xr");
        let library = dir.path().join("card.xr");
        std::fs::write(
            &library,
            "export component Card inherits Rectangle { width: 4px; }",
        )
        .unwrap();
        let uri = crate::completion::Workspace::new("file:///app.xr", std::iter::empty())
            .unwrap()
            .uri(&entry)
            .unwrap();
        let file = Workspace::new(&uri, std::iter::empty())
            .unwrap()
            .uri(&library)
            .unwrap();
        let source = r#"import { Card } from "card.xr";
            component Sibling inherits Rectangle { height: 9px; }
            export component App inherits Window { Card {} Sibling {} }"#;
        let analyze_overlay = |text: &str, prev: Analysis| {
            let workspace = Workspace::new(&uri, [(file.as_str(), text)].into_iter()).unwrap();
            reanalyze(&uri, source, Some(&workspace), prev)
        };
        let first = analyze_overlay(
            "export component Card inherits Rectangle { width: 1px; }",
            Default::default(),
        );
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let changed = analyze_overlay(
            "export component Card inherits Rectangle { width: 2px; }",
            first,
        );
        assert!(changed.diagnostics.is_empty(), "{:?}", changed.diagnostics);
        assert!(
            changed.frontend.reused_components().contains("Sibling"),
            "{:?}",
            changed.frontend.reused_components()
        );
        assert!(!changed.frontend.reused_components().contains("App"));
        let invalid = analyze_overlay(
            "export component Card inherits Rectangle { width: false; }",
            changed,
        );
        let diagnostic = &invalid.diagnostics[&file][0];
        assert_eq!(diagnostic["data"]["actual"], "bool");
        let repaired = analyze_overlay(
            "export component Card inherits Rectangle { width: 3px; }",
            invalid,
        );
        assert!(repaired.diagnostics.is_empty());
        assert!(repaired.frontend.reused_components().contains("Sibling"));
        let clean = analyze_overlay(
            "export component Card inherits Rectangle { width: 3px; }",
            Default::default(),
        );
        assert_eq!(repaired.diagnostics, clean.diagnostics);
        assert_eq!(repaired.inputs, clean.inputs);
        assert_eq!(repaired.symbols, clean.symbols);
    }

    #[test]
    fn quick_fix_uses_the_symbol_even_if_diagnostic_wording_changes() {
        let source = Source::new("Card {}");
        let error = Diagnostic::unknown_component(
            Span {
                line: 1,
                column: 1,
                source: 0,
            },
            "Card",
            "Resolve this declaration".to_owned(),
        );
        assert_eq!(
            source.diagnostic(error, "semantic")["data"]["missingComponent"],
            "Card"
        );
        let plain = Diagnostic::new(
            Span {
                line: 1,
                column: 1,
                source: 0,
            },
            "unknown element or component `Card`".to_owned(),
        );
        assert!(source.diagnostic(plain, "semantic").get("data").is_none());
    }
}
