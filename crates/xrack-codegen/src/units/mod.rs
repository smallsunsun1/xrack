//! Rust compilation units for one verified XR module. Never inspect the
//! generated Rust to infer ownership or to discover dependencies.
mod incremental;
pub(super) use incremental::Environment;
pub use incremental::{ComponentCache, Reuse};
mod panels;
mod parameters;
mod root;
use super::*;
pub(crate) use parameters::Bank;
use std::path::Path;

/// One build-system declaration. Sources are entry-relative module keys.
/// Dependencies name other units within the same compilation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitSpec {
    pub name: String,
    pub sources: BTreeSet<String>,
    pub dependencies: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Source {
    imports: BTreeSet<String>,
    cost: usize,
}

fn collect(op: OperationRef<'_>, source: &mut Source) -> Result<(), String> {
    source.cost += 1;
    if op.kind() == OperationKind::Instance {
        source.imports.insert(op.attr("component")?.to_owned());
    }
    for child in op.children() {
        collect(child, source)?;
    }
    Ok(())
}

/// Topological order, with deterministic tie-breaking independent of the
/// declaration order. A contiguous range can be merged without creating a cycle.
fn order(mut graph: BTreeMap<String, BTreeSet<String>>) -> Result<Vec<String>, String> {
    let mut ready = BTreeSet::new();
    let mut consumers = BTreeMap::<String, Vec<String>>::new();
    for (name, deps) in &graph {
        if deps.is_empty() {
            ready.insert(name.clone());
        }
        for dependency in deps {
            if !graph.contains_key(dependency) {
                return Err(format!(
                    "AOT unit {name} depends on unknown unit {dependency}"
                ));
            }
            consumers
                .entry(dependency.clone())
                .or_default()
                .push(name.clone());
        }
    }
    let mut result = Vec::with_capacity(graph.len());
    while let Some(name) = ready.pop_first() {
        graph.remove(&name);
        for consumer in consumers.remove(&name).unwrap_or_default() {
            if let Some(deps) = graph.get_mut(&consumer) {
                deps.remove(&name);
                if deps.is_empty() {
                    ready.insert(consumer);
                }
            }
        }
        result.push(name);
    }
    if !graph.is_empty() {
        return Err(format!("Unresolved or cyclic AOT dependencies: {graph:?}"));
    }
    Ok(result)
}

fn automatic(sources: &BTreeMap<String, Source>, budget: usize) -> Result<Vec<UnitSpec>, String> {
    let sorted = order(
        sources
            .iter()
            .map(|(k, v)| (k.clone(), v.imports.clone()))
            .collect(),
    )?;
    let mut units: Vec<UnitSpec> = Vec::new();
    let mut cost = 0;
    for key in sorted {
        let next = sources[&key].cost;
        if cost == 0 || cost + next > budget {
            units.push(UnitSpec {
                name: format!("unit_{}", units.len()),
                ..Default::default()
            });
            cost = 0;
        }
        if let Some(unit) = units.last_mut() {
            unit.sources.insert(key);
        }
        cost += next;
    }
    Ok(units)
}

/// Stable module ownership and actual edges derived from MLIR symbol references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilationPlan {
    /// Dependencies precede their consumers. The shared and root crates are implicit.
    units: Vec<UnitSpec>,
    owners: BTreeMap<String, Option<String>>,
    // Globals and their lazy registry live in the common crate. The bool
    // records exported handles as part of the worker's interface key.
    globals: BTreeMap<String, bool>,
    separate_values: bool,
    pub(crate) split_root: bool,
    panels: BTreeSet<String>,
    pub(crate) boundaries: BTreeSet<String>,
}

impl CompilationPlan {
    /// Let the final launcher supply constants from a tiny independent crate.
    pub fn with_separate_values(mut self) -> Self {
        self.separate_values = true;
        self
    }
    pub fn units(&self) -> &[UnitSpec] {
        &self.units
    }

    /// An empty list enables automatic grouping. A zero budget keeps one unit per source.
    pub fn build(module: &Module, declared: &[UnitSpec], budget: usize) -> Result<Self, String> {
        let mut symbols = BTreeMap::new();
        let mut globals = BTreeMap::new();
        let mut sources = BTreeMap::<String, Source>::new();
        for op in module
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            let symbol = op.attr("sym_name")?;
            if op.attribute("global") == Some("true") {
                globals.insert(symbol.to_owned(), op.attribute("exported") == Some("true"));
                symbols.insert(symbol.to_owned(), None);
                continue;
            }
            let origin = op.source_module();
            if let Some(key) = origin {
                collect(op, sources.entry(key.to_owned()).or_default())?;
            }
            symbols.insert(symbol.to_owned(), origin.map(str::to_owned));
        }
        if !symbols
            .iter()
            .any(|(name, owner)| owner.is_none() && !globals.contains_key(name))
        {
            return Err("Missing AOT root component".into());
        }
        for (key, source) in &mut sources {
            for reference in std::mem::take(&mut source.imports) {
                let Some(Some(target)) = symbols.get(&reference) else {
                    return Err(format!("Invalid AOT dependency from {key} to {reference}"));
                };
                if target != key {
                    source.imports.insert(target.clone());
                }
            }
        }
        let units = if declared.is_empty() {
            automatic(&sources, budget)?
        } else {
            declared.to_vec()
        };
        let mut ownership = BTreeMap::new();
        let mut by_name = BTreeMap::new();
        for unit in units {
            let name = unit.name.clone();
            if !valid_name(&name)
                || matches!(name.as_str(), "root" | "shared" | "mounts" | "values")
            {
                return Err(format!("Invalid AOT unit name {name:?}"));
            }
            for key in &unit.sources {
                if !sources.contains_key(key) {
                    return Err(format!(
                        "No selected component from {key} in AOT unit {name}"
                    ));
                }
                if let Some(other) = ownership.insert(key.clone(), name.clone()) {
                    return Err(format!("{key} assigned to both {other} and {name}"));
                }
            }
            if unit.sources.is_empty() || by_name.insert(name.clone(), unit).is_some() {
                return Err(format!("Empty or duplicate AOT unit {name}"));
            }
        }
        for key in sources.keys() {
            if !ownership.contains_key(key) {
                return Err(format!("Missing AOT unit for imported module {key}"));
            }
        }
        for (name, unit) in &mut by_name {
            let mut actual = BTreeSet::new();
            for key in &unit.sources {
                for reference in &sources[key].imports {
                    if ownership[reference] != *name {
                        actual.insert(ownership[reference].clone());
                    }
                }
            }
            if !declared.is_empty() {
                for dependency in &actual {
                    if !unit.dependencies.contains(dependency) {
                        return Err(format!("AOT unit {name} needs dependency {dependency}"));
                    }
                }
            } else {
                unit.dependencies = actual;
            }
        }
        let keys = order(
            by_name
                .iter()
                .map(|(k, u)| (k.clone(), u.dependencies.clone()))
                .collect(),
        )?;
        let units = keys
            .into_iter()
            .filter_map(|key| by_name.remove(&key))
            .collect();
        let owners = symbols
            .into_iter()
            .map(|(symbol, origin)| (symbol, origin.map(|key| ownership[&key].clone())))
            .collect();
        Ok(Self {
            units,
            owners,
            globals,
            separate_values: false,
            split_root: false,
            panels: BTreeSet::new(),
            boundaries: BTreeSet::new(),
        })
    }

    /// Bazel declares a fixed set of outputs before loading the document.
    /// Assign each non-root component independently, including declarations
    /// that share a file. Changing a body or adding a sibling never rebalances
    /// existing symbols. Every cross-shard reference uses a typed factory.
    pub fn partition_panels(module: &Module, root: &str, count: usize) -> Result<Self, String> {
        if !(1..=256).contains(&count) {
            return Err("Expected between 1 and 256 AOT panel shards".into());
        }
        let mut units: Vec<_> = (0..count)
            .map(|index| UnitSpec {
                name: format!("panel_{index}"),
                ..Default::default()
            })
            .collect();
        let mut owners = BTreeMap::new();
        let mut globals = BTreeMap::new();
        for op in module
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            let symbol = op.attr("sym_name")?;
            if op.attribute("global") == Some("true") {
                globals.insert(symbol.to_owned(), op.attribute("exported") == Some("true"));
                owners.insert(symbol.to_owned(), None);
                continue;
            }
            let owner = if symbol == root {
                None
            } else {
                // FNV-1a is independent of the process and host word size.
                let hash = symbol.bytes().fold(0xcbf29ce484222325u64, |v, b| {
                    (v ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
                let unit = &mut units[(hash % count as u64) as usize];
                unit.sources
                    .insert(op.source_module().unwrap_or(".").into());
                Some(unit.name.clone())
            };
            owners.insert(symbol.into(), owner);
        }
        if !owners.contains_key(root) || globals.contains_key(root) {
            return Err(format!("Missing AOT panel root {root}"));
        }
        let names = units
            .iter()
            .map(|unit| unit.name.clone())
            .collect::<Vec<_>>();
        Self {
            units,
            owners,
            globals,
            separate_values: true,
            split_root: true,
            panels: BTreeSet::new(),
            boundaries: BTreeSet::new(),
        }
        .with_panels(module, &names)
    }

    pub fn splits_root(&self) -> bool {
        self.split_root
    }

    pub fn symbols(&self, unit: &str) -> impl Iterator<Item = &str> {
        self.owners.iter().filter_map(move |(name, owner)| {
            (owner.as_deref() == Some(unit)).then_some(name.as_str())
        })
    }

    fn owner(&self, symbol: &str) -> Result<Option<&str>, String> {
        self.owners
            .get(symbol)
            .map(|v| v.as_deref())
            .ok_or_else(|| format!("Unplanned AOT component {symbol}"))
    }
}

fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && name != "_"
}

/// Internal generated ABI between sibling crates. Root accessors and local
/// implementation details keep the original single-crate visibility.
pub(super) fn link_visibility(external: bool) -> TokenStream {
    if external {
        quote!(#[doc(hidden)] pub)
    } else {
        TokenStream::new()
    }
}

pub struct GeneratedUnits {
    pub(super) cache: Option<ComponentCache>,
    pub(super) common: Ident,
    pub plan: CompilationPlan,
    pub shared: TokenStream,
    pub units: BTreeMap<String, TokenStream>,
    pub root: TokenStream,
    pub pack: Vec<u8>,
    pub parameters: Option<TokenStream>,
    pub(super) runtime_values: bool,
    pub mounts: Option<TokenStream>,
    pub(crate) contracts: TokenStream,
    pub(crate) registration: TokenStream,
    pools: Vec<std::cell::RefCell<parameters::Pool>>,
}

impl GeneratedUnits {
    fn new(plan: CompilationPlan, prefix: &str) -> Result<Self, String> {
        if !valid_name(prefix) {
            return Err(format!("Invalid AOT crate name {prefix:?}"));
        }
        let imports = |deps: Vec<&String>| {
            let shared = format_ident!("{prefix}_shared");
            let names = deps
                .into_iter()
                .filter(|name| !plan.panels.contains(*name))
                .map(|name| format_ident!("{prefix}_{name}"));
            quote! {
                #[allow(unused_imports)] use ::#shared::*;
                #(#[allow(unused_imports)] use ::#names::*;)*
            }
        };
        let root = imports(plan.units.iter().map(|u| &u.name).collect());
        let units = plan
            .units
            .iter()
            .map(|u| (u.name.clone(), imports(u.dependencies.iter().collect())))
            .collect();
        Ok(Self {
            cache: None,
            common: format_ident!("{prefix}_shared"),
            pools: if plan.separate_values {
                (0..=plan.units.len()).map(|_| Default::default()).collect()
            } else {
                Vec::new()
            },
            plan,
            root,
            units,
            shared: TokenStream::new(),
            pack: Vec::new(),
            parameters: None,
            runtime_values: false,
            mounts: None,
            contracts: TokenStream::new(),
            registration: TokenStream::new(),
        })
    }

    pub(super) fn export_record(&mut self, name: Ident) {
        let common = &self.common;
        self.root.extend(quote!(pub use ::#common::#name;));
    }

    pub(super) fn component(&mut self, symbol: &str, tokens: TokenStream) -> Result<(), String> {
        if let Some(&exported) = self.plan.globals.get(symbol) {
            if exported {
                self.export_record(ident(symbol));
            }
            self.contracts.extend(tokens);
            return Ok(());
        }
        let output = match self.plan.owner(symbol)? {
            None => &mut self.root,
            Some(key) => self
                .units
                .get_mut(key)
                .ok_or_else(|| format!("Missing AOT output {key}"))?,
        };
        output.extend(tokens);
        Ok(())
    }

    pub(super) fn bank(&self, symbol: &str) -> Result<Option<Bank<'_>>, String> {
        if self.pools.is_empty() {
            return Ok(None);
        }
        let index = match self.plan.owner(symbol)? {
            None => 0,
            Some(key) => {
                1 + self
                    .plan
                    .units
                    .iter()
                    .position(|u| u.name == key)
                    .ok_or("Missing AOT value bank")?
            }
        };
        Ok(Some(Bank {
            index,
            runtime_values: self.runtime_values,
            pool: &self.pools[index],
        }))
    }
    pub(super) fn external(&self, symbol: &str) -> Result<bool, String> {
        Ok(self.plan.globals.contains_key(symbol) || self.plan.owner(symbol)?.is_some())
    }
}

/// Emit all crates in one traversal, with one shared asset writer.
pub fn generate(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &Path,
    prefix: &str,
    plan: CompilationPlan,
    pack: Option<&str>,
) -> Result<GeneratedUnits, String> {
    generate_in(
        module,
        assets,
        translations,
        entry_file,
        prefix,
        plan,
        pack,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn generate_in(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &Path,
    prefix: &str,
    plan: CompilationPlan,
    pack: Option<&str>,
    cache: Option<&mut ComponentCache>,
) -> Result<GeneratedUnits, String> {
    generate_to(
        module,
        assets,
        translations,
        entry_file,
        prefix,
        plan,
        pack,
        None,
        cache,
    )
}

pub struct NativePack<'a> {
    pub name: &'a str,
    pub runfile: &'a str,
    pub interface: u64,
    pub runtime_values: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn generate_to(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &Path,
    prefix: &str,
    plan: CompilationPlan,
    pack: Option<&str>,
    native: Option<NativePack<'_>>,
    mut cache: Option<&mut ComponentCache>,
) -> Result<GeneratedUnits, String> {
    let mut result = GeneratedUnits::new(plan, prefix)?;
    // Move the previous generation out. Never publish partial entries.
    result.cache = cache.as_deref_mut().map(std::mem::take);
    let mut buffers = if pack.is_some() {
        AssetWriter::packed()
    } else {
        AssetWriter::default()
    };
    buffers.modular = true;
    let mut mounted_interface = None;
    if let Some(external) = native {
        if pack.is_some() {
            return Err("Select one resource output".into());
        }
        if external.runtime_values && !result.plan.separate_values {
            return Err("AOT runtime values require literal banks".into());
        }
        result.runtime_values = external.runtime_values;
        if external.runtime_values && !result.plan.panels.is_empty() {
            mounted_interface = Some(external.interface);
        }
        buffers.runtime_pack = Some(crate::native_assets::lookups(
            external.name,
            external.runfile,
            mounted_interface.is_none().then_some(external.interface),
            translations.is_some(),
            true,
            external.runtime_values,
        ));
        if let Some(plan) = &assets.mesh_plan {
            buffers.external_meshes.extend(plan.keys().cloned());
        }
        let common = &result.common;
        result.root.extend(quote!(pub use ::#common::xrack_assets;));
    }
    let shared = generate_with_resources(
        module,
        &assets.images,
        &assets.fonts,
        &assets.paths,
        &assets.scene,
        translations,
        false,
        entry_file.to_str().ok_or("Invalid AOT entry path")?,
        &mut buffers,
        Some(&mut result),
    )?;
    if let Some(name) = pack {
        (result.shared, result.pack) = buffers.finish(name, shared);
    } else {
        result.shared = shared;
    }
    result.shared.extend(std::mem::take(&mut result.contracts));
    parameters::emit(&mut result, mounted_interface);
    result.emit_mounts(prefix)?;
    if let (Some(destination), Some(completed)) = (cache, result.cache.take()) {
        *destination = completed;
    }
    Ok(result)
}
