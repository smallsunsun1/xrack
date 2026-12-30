//! MLIR transfer rewrites. A writer names one concrete subresource
//! version. Repeated uses retain their common SSA producer.
use super::native::with_session;
use crate::xrg_ffi::xrackXrgForwardRows;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Store {
    pub producer: u32,
    pub layout: u32,
    pub imported: bool,
    pub exported: bool,
    pub dedicated: bool,
    pub ordered: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub store: Store,
    pub layout: u32,
    pub ordered: bool,
}

pub fn forward(reads: &[Read]) -> Result<Vec<Option<u32>>, String> {
    if reads.is_empty() {
        return Ok(Vec::new());
    }
    if reads.len() > i32::MAX as usize {
        return Err("too many image transfers".into());
    }
    with_session(|session| {
        let mut module = session.build(|root| {
            let ops = crate::xrg_ops::Builder(root);
            let mut writes = BTreeMap::new();
            let mut results = Vec::with_capacity(reads.len());
            for read in reads {
                let s = read.store;
                if s.producer == u32::MAX {
                    return Err("invalid source row index".into());
                }
                let image = if let Some(&(prior, value)) = writes.get(&s.producer) {
                    if prior != s {
                        return Err("inconsistent image producer".into());
                    }
                    value
                } else {
                    let rows = ops.rows(s.producer)?;
                    let image = ops.store_rows(
                        rows,
                        s.layout,
                        s.imported,
                        s.exported,
                        s.dedicated,
                        s.ordered,
                    )?;
                    writes.insert(s.producer, (s, image));
                    image
                };
                results.push(ops.load_rows(image, read.layout, read.ordered)?);
            }
            ops.outputs(&results)
        })?;
        let mut outputs = vec![u32::MAX; reads.len()];
        // SAFETY: the MLIR session owns this verified graph. The call
        // writes at most one producer ID per requested terminal row value.
        if !unsafe { xrackXrgForwardRows(module.as_raw_mut(), outputs.as_mut_ptr(), outputs.len()) }
        {
            return Err("XRG transfer optimization failed".into());
        }
        outputs
            .into_iter()
            .zip(reads)
            .map(|(id, r)| {
                if id == u32::MAX {
                    Ok(None)
                } else if id == r.store.producer && r.layout == r.store.layout {
                    Ok(Some(id))
                } else {
                    Err("invalid forwarded transfer".into())
                }
            })
            .collect()
    })
}

#[test]
fn xrg_row_fanout_keeps_ordered_and_incompatible_reads() -> Result<(), String> {
    let store = Store {
        producer: 9,
        layout: 31,
        imported: false,
        exported: false,
        dedicated: false,
        ordered: false,
    };
    let a = Read {
        store,
        layout: 31,
        ordered: false,
    };
    let b = Read { ordered: true, ..a };
    let c = Read { layout: 12, ..a };
    assert_eq!(forward(&[a, b, c, a])?, [Some(9), None, None, Some(9)]);
    for s in [
        Store {
            imported: true,
            ..store
        },
        Store {
            exported: true,
            ..store
        },
        Store {
            dedicated: true,
            ..store
        },
        Store {
            ordered: true,
            ..store
        },
    ] {
        let other = Read { store: s, ..a };
        assert_eq!(forward(&[other])?, [None]);
        assert!(forward(&[a, other]).is_err());
    }
    Ok(())
}
