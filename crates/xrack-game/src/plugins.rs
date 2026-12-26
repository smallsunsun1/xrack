//! Reproducible native plugin sets. Ship code as normal Rust dependencies.
//! A bundle selects only explicitly registered host factories.
use crate::{
    Game, GameModule,
    scenes::{ModuleRequirement, SceneCatalog},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginBundle {
    format: u32,
    roots: Vec<String>,
    modules: Vec<ModuleRequirement>,
}
impl PluginBundle {
    pub fn modules(&self) -> &[ModuleRequirement] {
        &self.modules
    }
    fn validate(&self) -> io::Result<()> {
        SceneCatalog::default().set_modules(&self.modules)?;
        if self.format != 1
            || self.roots.is_empty()
            || self.roots.len() > 64
            || self.roots.iter().collect::<BTreeSet<_>>().len() != self.roots.len()
            || self
                .roots
                .iter()
                .any(|k| !self.modules.iter().any(|m| &m.id == k))
        {
            return Err(io::Error::other("Invalid XRack module bundle"));
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        Ok(serde_json::to_vec_pretty(self)?)
    }
    /// Write the portable selection to a new file. Native code stays in
    /// the host's normal Cargo dependency graph.
    pub fn write(&self, path: &std::path::Path) -> io::Result<()> {
        use std::io::Write;
        let bytes = self.encode()?;
        let mut file = std::fs::File::create_new(path)?;
        file.write_all(&bytes)?;
        file.sync_all()
    }
    pub fn read(path: &std::path::Path) -> io::Result<Self> {
        Self::decode(&crate::project::read_file(path, 65536)?)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > 65536 {
            return Err(io::Error::other("Module bundle exceeds 64 KiB"));
        }
        let bundle: Self = serde_json::from_slice(bytes)?;
        bundle.validate()?;
        Ok(bundle)
    }
}
struct Factory {
    version: u32,
    deps: Vec<ModuleRequirement>,
    install: fn(Game) -> io::Result<Game>,
}
#[derive(Default)]
pub struct PluginCatalog(BTreeMap<String, Factory>);
impl PluginCatalog {
    pub fn register<M: GameModule>(
        &mut self,
        deps: Vec<ModuleRequirement>,
    ) -> io::Result<&mut Self> {
        let mut check = deps.clone();
        check.push(ModuleRequirement {
            id: M::ID.to_owned(),
            version: M::VERSION,
        });
        SceneCatalog::default().set_modules(&check)?;
        if self.0.contains_key(M::ID) {
            return Err(io::Error::other(format!("Duplicate module {}", M::ID)));
        }
        self.0.insert(
            M::ID.to_owned(),
            Factory {
                version: M::VERSION,
                deps,
                install: Game::module::<M>,
            },
        );
        Ok(self)
    }

    /// Exact versions in topological order. Registration order and file
    /// system iteration cannot change a released simulation.
    pub fn resolve(&self, roots: &[&str]) -> io::Result<PluginBundle> {
        fn visit(
            catalog: &PluginCatalog,
            id: &str,
            active: &mut BTreeSet<String>,
            done: &mut Vec<ModuleRequirement>,
        ) -> io::Result<()> {
            if done.iter().any(|m| m.id == id) {
                return Ok(());
            }
            let factory = catalog
                .0
                .get(id)
                .ok_or_else(|| io::Error::other(format!("Unknown module {id}")))?;
            if active.len() >= 64 || !active.insert(id.into()) {
                return Err(io::Error::other(format!(
                    "Cyclic or too deep module graph at {id}"
                )));
            }
            for dep in &factory.deps {
                if catalog.0.get(&dep.id).map(|f| f.version) != Some(dep.version) {
                    return Err(io::Error::other(format!(
                        "Module {id} needs {} version {}",
                        dep.id, dep.version
                    )));
                }
                visit(catalog, &dep.id, active, done)?;
            }
            active.remove(id);
            if done.len() >= 64 {
                return Err(io::Error::other("Too many modules"));
            }
            done.push(ModuleRequirement {
                id: id.to_owned(),
                version: factory.version,
            });
            Ok(())
        }
        let mut modules = Vec::new();
        for id in roots {
            visit(self, id, &mut BTreeSet::new(), &mut modules)?;
        }
        let bundle = PluginBundle {
            format: 1,
            roots: roots.iter().map(|id| (*id).to_owned()).collect(),
            modules,
        };
        bundle.validate()?;
        Ok(bundle)
    }
    pub fn install(&self, game: Game, bundle: &PluginBundle) -> io::Result<Game> {
        bundle.validate()?;
        let requested: Vec<_> = bundle.roots.iter().map(String::as_str).collect();
        if self.resolve(&requested)? != *bundle {
            return Err(io::Error::other(
                "Host module versions or dependency order changed",
            ));
        }
        let mut next = game;
        for dep in &bundle.modules {
            next = (self.0[&dep.id].install)(next)?;
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    macro_rules! plugin {
        ($name:ident,$id:literal) => {
            #[derive(Default)]
            struct $name;
            impl crate::Plugin for $name {
                fn build(self, _: &mut xrack_ecs::World, _: &mut xrack_ecs::Schedule) {}
            }
            impl GameModule for $name {
                const ID: &'static str = $id;
            }
        };
    }
    plugin!(A, "example.a");
    plugin!(B, "example.b");
    plugin!(C, "example.c");
    fn need<T: GameModule>() -> ModuleRequirement {
        ModuleRequirement {
            id: T::ID.into(),
            version: T::VERSION,
        }
    }
    #[test]
    fn separate_hosts_share_a_lock_without_overwriting_files() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("xrack-modules-{}.json", std::process::id()));
        let mut producer = PluginCatalog::default();
        producer
            .register::<A>(vec![])?
            .register::<B>(vec![need::<A>()])?;
        let bundle = producer.resolve(&[B::ID])?;
        bundle.write(&path)?;
        let stored = PluginBundle::read(&path);
        let duplicate = bundle.write(&path);
        std::fs::remove_file(&path)?;
        assert_eq!(duplicate.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let mut stored = stored?;
        assert_eq!(stored, bundle);
        let mut host = PluginCatalog::default();
        host.register::<B>(vec![need::<A>()])?;
        assert!(host.install(Game::new("test")?, &stored).is_err());
        host.register::<A>(vec![])?;
        host.install(Game::new("test")?, &stored)?;
        stored.modules.reverse();
        assert!(host.install(Game::new("test")?, &stored).is_err());
        assert!(PluginBundle::decode(&vec![b' '; 65537]).is_err());
        Ok(())
    }

    #[test]
    fn package_resolves_once_and_rejects_cycles_and_version_drift() -> io::Result<()> {
        let mut catalog = PluginCatalog::default();
        catalog
            .register::<C>(vec![need::<A>()])?
            .register::<A>(vec![])?
            .register::<B>(vec![need::<A>()])?;
        let bundle = catalog.resolve(&[B::ID, C::ID])?;
        assert_eq!(bundle.modules(), [need::<A>(), need::<B>(), need::<C>()]);
        let mut decoded = PluginBundle::decode(&bundle.encode()?)?;
        let game = catalog.install(Game::new("test")?, &decoded)?;
        game.start(crate::map::WorldMap::new([8, 8], [16, 16])?)?;
        decoded.modules[0].version = 2;
        assert!(catalog.install(Game::new("test")?, &decoded).is_err());
        let mut cycle = PluginCatalog::default();
        cycle
            .register::<A>(vec![need::<B>()])?
            .register::<B>(vec![need::<A>()])?;
        assert!(cycle.resolve(&[A::ID]).is_err());
        assert!(cycle.resolve(&["missing"]).is_err());
        Ok(())
    }
}
