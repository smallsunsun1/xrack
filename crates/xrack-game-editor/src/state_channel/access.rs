//! The seat table is deployment data and is never packaged with the project.
use super::invalid;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::Path,
};
use xrack_game::{
    replication::NetId,
    transport::{Accounts, Identity, Role},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seat {
    account: u64,
    owner: u32,
}

pub struct StateAccess {
    pub(super) identity: Identity,
    pub(super) accounts: Accounts,
    pub(super) seats: BTreeMap<NetId, Option<u32>>,
}
impl StateAccess {
    pub fn load(tls: &Path, accounts: &Path, seats: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(seats)?.take(262145).read_to_end(&mut bytes)?;
        if bytes.len() > 262144 {
            return Err(invalid("State seat table exceeds 256 KiB"));
        }
        let rows: Vec<Seat> = serde_json::from_slice(&bytes)?;
        Self::new(
            Identity::load(tls)?,
            Accounts::load(accounts)?,
            rows.into_iter().map(|row| (NetId(row.account), row.owner)),
        )
    }

    pub fn new(
        identity: Identity,
        accounts: Accounts,
        assigned: impl IntoIterator<Item = (NetId, u32)>,
    ) -> io::Result<Self> {
        let roles: BTreeMap<_, _> = accounts.roles().collect();
        let mut owners = BTreeSet::new();
        let mut seats = BTreeMap::new();
        for (account, owner) in assigned {
            if owner == 0
                || roles.get(&account) != Some(&Role::Player)
                || !owners.insert(owner)
                || seats.insert(account, Some(owner)).is_some()
            {
                return Err(invalid(
                    "Each player must have a distinct account and nonzero seat",
                ));
            }
        }
        for (id, role) in roles {
            match role {
                Role::Viewer => {
                    seats.insert(id, None);
                }
                Role::Player if !seats.contains_key(&id) => {
                    return Err(invalid("Missing seat for a player account"));
                }
                // Room and editor credentials do not admit game clients.
                _ => {}
            }
        }
        if seats.is_empty() {
            return Err(invalid("Expected at least one player or viewer"));
        }
        Ok(Self {
            identity,
            accounts,
            seats,
        })
    }
}
