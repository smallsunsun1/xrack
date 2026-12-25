//! Scene group ports shared by interpreted and compiled actors.
use super::invalid;
use crate::{
    groups::{Delivery, GroupMessage, Groups},
    map::Placement,
};
use std::io;
use xrack_ecs::{EditError, Registry};

const OWNER: &str = "Groups";

pub(super) fn register(r: &mut Registry) -> Result<(), EditError> {
    r.register_method::<Groups, (String,), bool>(OWNER, "join-group", &["name"], |s, (name,)| {
        s.join(&name)
    })?;
    r.register_method::<Groups, (String,), bool>(OWNER, "leave-group", &["name"], |s, (name,)| {
        Ok(s.leave(&name))
    })?;
    r.register_query::<Groups, (String,), bool>(OWNER, "in-group", &["name"], |s, (name,)| {
        Ok(s.contains(&name))
    })?;
    r.register_query::<Groups, (String,), i64>(OWNER, "group-size", &["name"], |s, (name,)| {
        Ok(s.size(&name) as i64)
    })?;
    r.register_query::<Groups, (String,), i64>(
        OWNER,
        "first-in-group",
        &["name"],
        |s, (name,)| Ok(s.first(&name).unwrap_or(0).into()),
    )?;
    for (op, delivery) in [
        ("notify-group", Delivery::Forward),
        ("notify-group-reverse", Delivery::Reverse),
        ("notify-group-unique", Delivery::Unique),
        ("notify-group-unique-reverse", Delivery::UniqueReverse),
    ] {
        r.register_method::<Groups, (String, i64), ()>(
            OWNER,
            op,
            &["name", "value"],
            move |s, (name, value)| s.notify(&name, value, delivery),
        )?;
    }
    r.register_ordered_event::<Groups, GroupMessage, (String, i64)>(
        OWNER,
        "group-message",
        &["name", "value"],
        |event| Some((event.recipient, (event.group.clone(), event.value))),
    )
}

/// Only inspect the individual memberships on a rejected index rebuild.
/// Never include user-defined message contents in a diagnostic.
pub(super) fn explain_index_error(world: &xrack_ecs::World, error: EditError) -> io::Error {
    for (entity, groups) in world.query::<Groups>() {
        let Some(placement) = world.get::<Placement>(entity) else {
            continue;
        };
        if groups.validate().is_ok() {
            continue;
        }
        let mut seen = std::collections::BTreeSet::new();
        if let Some(index) = groups.names().position(|name| !seen.insert(name)) {
            return invalid(&format!(
                "object #{}: Groups.names[{index}] duplicates an earlier membership",
                placement.id
            ));
        }
        return invalid(&format!("object #{}: Groups ({error:?})", placement.id));
    }
    io::Error::other(error)
}
