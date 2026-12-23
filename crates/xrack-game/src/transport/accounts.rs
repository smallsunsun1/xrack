//! Stable application identities derived exclusively from verified TLS
//! leaf certificates. The server owns the mapping and access policy.
use super::*;
use std::{
    fs::File,
    io::Read,
    path::{Component, Path},
};
use tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Viewer,
    Room,
    Player,
    Editor,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: u64,
    role: Role,
    certificate: String,
}
pub struct Accounts {
    identities: BTreeMap<Vec<u8>, NetId>,
    roles: BTreeMap<NetId, Role>,
}
impl Accounts {
    /// Load a JSON array with a unique nonzero ID and one certificate per
    /// account. Paths are relative to the policy file's directory.
    pub fn load(path: &Path) -> io::Result<Self> {
        let path = path.canonicalize()?;
        let dir = path
            .parent()
            .ok_or_else(|| invalid("missing accounts directory"))?;
        let mut bytes = Vec::new();
        File::open(&path)?.take(1_048_577).read_to_end(&mut bytes)?;
        if bytes.len() > 1_048_576 {
            return Err(invalid("oversized access policy"));
        }
        let entries: Vec<Entry> = serde_json::from_slice(&bytes)?;
        if entries.is_empty() || entries.len() > 4096 {
            return Err(invalid("invalid account count"));
        }
        let mut accounts = Self {
            identities: Default::default(),
            roles: Default::default(),
        };
        for e in entries {
            let rel = Path::new(&e.certificate);
            if !rel.components().all(|p| matches!(p, Component::Normal(_))) {
                return Err(invalid("invalid certificate path"));
            }
            let cert = dir.join(rel).canonicalize()?;
            if !cert.starts_with(dir) || !cert.is_file() || cert.metadata()?.len() > 131072 {
                return Err(invalid("invalid account certificate"));
            }
            let leaf = CertificateDer::from_pem_file(cert).map_err(io::Error::other)?;
            let id = NetId(e.id);
            if e.id == 0
                || accounts
                    .identities
                    .insert(leaf.as_ref().to_vec(), id)
                    .is_some()
                || accounts.roles.insert(id, e.role).is_some()
            {
                return Err(invalid("zero or duplicate account or certificate"));
            }
        }
        Ok(accounts)
    }
    /// Server-owned account roles, without certificate material.
    pub fn roles(&self) -> impl ExactSizeIterator<Item = (NetId, Role)> + '_ {
        self.roles.iter().map(|(&id, &role)| (id, role))
    }
    pub(super) fn resolve(&self, certificate: &[u8]) -> Option<NetId> {
        self.identities.get(certificate).copied()
    }
}
impl Listener {
    pub fn restrict(&mut self, accounts: Accounts) -> io::Result<()> {
        if self.acceptor.is_none() || self.started {
            return Err(invalid(
                "install TLS and accounts before polling the listener",
            ));
        }
        self.accounts = Some(accounts);
        Ok(())
    }
    pub fn authenticated(&self) -> bool {
        self.accounts.is_some()
    }
    pub fn is_room(&self, id: NetId) -> bool {
        self.accounts
            .as_ref()
            .is_some_and(|acl| acl.roles.get(&id) == Some(&Role::Room))
    }
    pub fn can_play(&self, id: NetId) -> bool {
        self.accounts
            .as_ref()
            .is_none_or(|acl| acl.roles.get(&id) == Some(&Role::Player))
    }
    pub fn can_edit(&self, id: NetId) -> bool {
        self.accounts
            .as_ref()
            .is_none_or(|acl| acl.roles.get(&id) == Some(&Role::Editor))
    }
}
