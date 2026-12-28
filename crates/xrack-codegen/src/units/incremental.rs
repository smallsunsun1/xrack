//! The component emitter can see its own optimized IR and the alias and
//! declaration surfaces of its children. Keep owned snapshots, never MLIR
//! handles. Publish just one complete generation per compiler session.
use super::*;

#[derive(Default, Debug)]
pub struct Reuse {
    pub dependencies: BTreeMap<String, BTreeSet<String>>,
    pub interfaces_changed: BTreeSet<String>,
    pub generated: BTreeSet<String>,
    pub reused: BTreeSet<String>,
    /// Actual emission order, including the root. The unit plan alone does
    /// not preserve declaration order when siblings change places.
    pub unit_members: BTreeMap<String, Vec<String>>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Environment {
    pub entry: String,
    pub common: String,
    pub plan: CompilationPlan,
    pub records: Vec<Vec<u8>>,
    pub images: Vec<(String, String)>,
    pub paths: Vec<(String, String)>,
    pub markdown: Vec<(String, String)>,
    pub initialize_once: bool,
    pub visual_cache: bool,
    pub runtime_values: bool,
    pub fonts: bool,
    pub locale: bool,
    pub appearance: bool,
    pub translations: bool,
}

#[derive(PartialEq, Eq)]
struct Interface {
    declarations: Vec<xrack_mlir::Declaration>,
    properties: xrack_mlir::AliasSnapshot,
    callbacks: xrack_mlir::AliasSnapshot,
}

#[derive(Default)]
pub struct ComponentCache {
    environment: Option<Environment>,
    interfaces: BTreeMap<String, Interface>,
    fragments: BTreeMap<String, Fragment>,
    reuse: Reuse,
}

impl ComponentCache {
    pub fn reuse(&self) -> &Reuse {
        &self.reuse
    }

    pub(crate) fn begin(
        &mut self,
        module: &Module,
        environment: Environment,
        properties: &BTreeMap<&str, AliasGraph<'_>>,
        callbacks: &BTreeMap<&str, AliasGraph<'_>>,
    ) -> Result<(), String> {
        self.reuse = Reuse::default();
        if self.environment.as_ref() != Some(&environment) {
            self.fragments.clear();
        }

        let mut interfaces = BTreeMap::new();
        let mut parents = BTreeMap::<String, Vec<String>>::new();
        for op in module
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            let name = op.attr("sym_name")?;
            if environment.plan.splits_root() {
                let unit = environment.plan.owner(name)?.unwrap_or("root");
                self.reuse
                    .unit_members
                    .entry(unit.into())
                    .or_default()
                    .push(name.into());
            }
            let mut source = Source::default();
            collect(op, &mut source)?;
            for child in &source.imports {
                parents.entry(child.clone()).or_default().push(name.into());
            }
            self.reuse.dependencies.insert(name.into(), source.imports);
            let mut declarations = vec![op.declaration()];
            for member in op.children().filter(|child| {
                matches!(
                    child.kind(),
                    OperationKind::Property | OperationKind::Callback
                )
            }) {
                declarations.push(member.declaration());
                declarations.extend(
                    member
                        .children_of(OperationKind::Return)
                        .map(|r| r.declaration()),
                );
            }
            // Even private forwarding links can change canonical storage
            // several instances above the component that declares them.
            let surface = Interface {
                declarations,
                properties: properties
                    .get(name)
                    .ok_or("missing component alias graph")?
                    .snapshot(),
                callbacks: callbacks
                    .get(name)
                    .ok_or("missing callback alias graph")?
                    .snapshot(),
            };
            if self.interfaces.get(name) != Some(&surface) {
                self.reuse.interfaces_changed.insert(name.into());
            }
            interfaces.insert(name.to_owned(), surface);
        }
        self.fragments.retain(|k, _| interfaces.contains_key(k));
        self.environment = Some(environment);
        self.interfaces = interfaces;
        let mut pending = self.reuse.interfaces_changed.clone();
        while let Some(name) = pending.pop_first() {
            self.fragments.remove(&name);
            if let Some(users) = parents.remove(&name) {
                pending.extend(users);
            }
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Key {
    ir: Vec<u8>,
    start: Option<(usize, usize, usize)>,
}

struct Fragment {
    key: Key,
    tokens: TokenStream,
    api: TokenStream,
    registration: TokenStream,
    values: parameters::Pool,
}

impl GeneratedUnits {
    pub(crate) fn key(&self, symbol: &str, op: OperationRef<'_>) -> Result<Option<Key>, String> {
        if self.cache.is_none() {
            return Ok(None);
        }
        let start = self.bank(symbol)?.map(|bank| {
            let pool = bank.pool.borrow();
            (bank.index, pool.words.len(), pool.strings.len())
        });
        Ok(Some(Key {
            ir: op.definition_bytes(),
            start,
        }))
    }

    pub(crate) fn replay(&mut self, symbol: &str, key: &Key) -> Result<bool, String> {
        let Some(fragment) = self
            .cache
            .as_ref()
            .and_then(|cache| cache.fragments.get(symbol))
            .filter(|entry| entry.key == *key)
        else {
            return Ok(false);
        };
        if let Some(bank) = self.bank(symbol)? {
            let mut pool = bank.pool.borrow_mut();
            pool.words.extend_from_slice(&fragment.values.words);
            pool.strings.extend_from_slice(&fragment.values.strings);
        }
        let tokens = fragment.tokens.clone();
        self.contracts.extend(fragment.api.clone());
        self.registration.extend(fragment.registration.clone());
        self.component(symbol, tokens)?;
        if let Some(cache) = &mut self.cache {
            cache.reuse.reused.insert(symbol.into());
        }
        Ok(true)
    }

    pub(crate) fn remember(
        &mut self,
        symbol: &str,
        key: Key,
        tokens: &TokenStream,
        api: &TokenStream,
        registration: &TokenStream,
    ) -> Result<(), String> {
        // Slots are relative to the bank, not the component. A preceding
        // edit that moved the start offset forces regeneration.
        let mut values = parameters::Pool::default();
        if let (Some((_, words, strings)), Some(bank)) = (key.start, self.bank(symbol)?) {
            let pool = bank.pool.borrow();
            values.words.extend_from_slice(&pool.words[words..]);
            values.strings.extend_from_slice(&pool.strings[strings..]);
        }
        if let Some(cache) = &mut self.cache {
            cache.reuse.generated.insert(symbol.into());
            cache.fragments.insert(
                symbol.into(),
                Fragment {
                    key,
                    tokens: tokens.clone(),
                    api: api.clone(),
                    registration: registration.clone(),
                    values,
                },
            );
        }
        Ok(())
    }
}
