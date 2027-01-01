//! One frontend per editor document, preview host or persistent build worker.
//! Backends consume the checked result without owning the parser or analysis cache.

use crate::{
    SourceContext, SourceDependencies, declare_handles,
    modules::{self, ModuleError, ParseCache, normalize_source_path},
    semantic::{self, AnalysisCache, CheckedComponent},
};
use std::{borrow::Cow, collections::BTreeSet, path::Path};
use xrack_syntax::ast::{Diagnostic, Document};

/// Immutable input to a backend. The syntax includes synthesized handle
/// declarations, and the bodies are in declaration order after slot placement.
pub struct CheckedDocument<'a> {
    syntax: Cow<'a, Document>,
    components: Vec<CheckedComponent>,
}

impl CheckedDocument<'_> {
    pub fn syntax(&self) -> &Document {
        &self.syntax
    }
    pub fn components(&self) -> &[CheckedComponent] {
        &self.components
    }
}

#[derive(Default)]
pub struct FrontendSession {
    syntax: ParseCache,
    analysis: AnalysisCache,
    dependencies: SourceDependencies,
}

impl FrontendSession {
    /// CLI invocations have no later edit that could use a retained snapshot.
    pub fn single_use() -> Self {
        Self {
            syntax: ParseCache::single_use(),
            ..Self::default()
        }
    }

    pub fn resolve(
        &mut self,
        source: &str,
        file: &Path,
        context: SourceContext<'_>,
    ) -> Result<Document, ModuleError> {
        self.resolve_with(source, file, context, |_| {})
    }

    /// Editors can index local declarations even if a dependency fails later.
    pub fn resolve_with(
        &mut self,
        source: &str,
        file: &Path,
        context: SourceContext<'_>,
        inspect_entry: impl FnOnce(&Document),
    ) -> Result<Document, ModuleError> {
        self.dependencies = SourceDependencies::default();
        self.syntax.reused = 0;
        self.analysis.reset_reuse();
        let key = if self.syntax.single_use || matches!(context, SourceContext::Standalone { .. }) {
            file.to_owned()
        } else {
            normalize_source_path(file)
        };
        let result = self.syntax.parse(&key, file, source).and_then(|entry| {
            inspect_entry(&entry);
            modules::resolve_source(
                entry,
                file,
                context,
                &mut self.syntax,
                &mut self.dependencies,
            )
        });
        self.syntax.retain_inputs(&key, &self.dependencies);
        result
    }

    pub fn take_dependencies(&mut self) -> SourceDependencies {
        std::mem::take(&mut self.dependencies)
    }

    pub fn reused_sources(&self) -> usize {
        self.syntax.reused
    }
    pub fn reused_components(&self) -> &BTreeSet<String> {
        self.analysis.reused()
    }

    /// Validate the selected entry and its entire composition. Publish only
    /// after all component bodies and cross-component cycles have been checked.
    pub fn analyze<'a>(
        &mut self,
        document: &'a Document,
    ) -> Result<CheckedDocument<'a>, Vec<Diagnostic>> {
        self.analysis.reset_reuse();
        let syntax = declare_handles(document);
        let cache = (!self.syntax.single_use).then_some(&mut self.analysis);
        let components = semantic::check_components(&syntax, cache)?;
        Ok(CheckedDocument { syntax, components })
    }
}
