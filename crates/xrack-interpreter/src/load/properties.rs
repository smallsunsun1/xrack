//! Resolve MLIR spellings at the boundary, without a second property list.
use super::{Op, attribute, unsupported};
use crate::Result;
use xrack_syntax::property::PropertyId;

pub(super) fn property_id(op: Op<'_>) -> Result<PropertyId> {
    let name = attribute(op, "name")?;
    PropertyId::parse(name).ok_or_else(|| unsupported(op, &format!("visual property {name}")))
}
