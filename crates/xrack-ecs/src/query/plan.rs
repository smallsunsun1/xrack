//! Range selection for dense, sparse and change-filtered tuples.
use super::*;
pub(crate) struct Span {
    pub group: usize,
    pub offsets: [usize; 8],
    pub len: usize,
}

// All nonempty columns must belong to the same published layout. Missing
// optional columns use a sentinel and never produce a reference.
pub(super) fn borrowed_spans<const N: usize>(
    terms: &[Access],
    columns: &[Option<Borrow<'_>>; N],
) -> Option<Vec<Span>> {
    if N < 2 || columns[0].as_ref()?.erased().runs().is_empty() {
        return None;
    }
    table_spans(
        terms,
        &columns.each_ref().map(|c| c.as_ref().map(Borrow::erased)),
    )
}

pub(super) fn table_spans(terms: &[Access], columns: &[Option<&dyn Erased>]) -> Option<Vec<Span>> {
    if terms.is_empty() || terms.iter().any(|a| a.change.is_some()) {
        return None;
    }
    let lead = columns[0]?;
    if lead.runs().is_empty()
        || columns
            .iter()
            .flatten()
            .any(|c| !c.entities().is_empty() && c.runs().is_empty())
    {
        return None;
    }
    let mut spans = Vec::new();
    'group: for first in lead.runs() {
        let mut offsets = [usize::MAX; 8];
        offsets[0] = first.start;
        for i in 1..terms.len() {
            let matched = columns[i].and_then(|col| {
                let runs = col.runs();
                runs.binary_search_by_key(&first.group, |r| r.group)
                    .ok()
                    .map(|j| runs[j])
            });
            match matched {
                Some(_) if terms[i].presence == Some(false) => continue 'group,
                None if terms[i].required => continue 'group,
                Some(run) => {
                    debug_assert_eq!(run.len, first.len);
                    offsets[i] = run.start;
                }
                None => {}
            }
        }
        spans.push(Span {
            offsets,
            group: first.group,
            len: first.len,
        });
    }
    Some(spans)
}

// Match by group identity, not by equal column sizes. A non-packed
// column is safe to zip only after verifying the complete entity order.
pub(super) fn write_spans(
    columns: &Columns<'_>,
    terms: &[Access],
    strategy: crate::BatchingStrategy,
) -> Option<Vec<Span>> {
    let Source::World(world) = &columns.source else {
        return None;
    };
    if terms.iter().any(|t| t.change.is_some()) {
        return None;
    }
    let writes = terms.iter().take_while(|t| t.write);
    let first = world.columns.get(&terms[0].id)?;
    if !strategy.worth_splitting(first.entities().len()) {
        return None;
    }
    let mut others = Vec::with_capacity(terms.len() - 1);
    for term in writes.skip(1) {
        let col = world.columns.get(&term.id)?;
        if !strategy.worth_splitting(col.entities().len()) {
            return None;
        }
        others.push(col.as_ref());
    }
    if first.runs().is_empty() || others.iter().any(|c| c.runs().is_empty()) {
        return others
            .iter()
            .all(|c| c.entities() == first.entities())
            .then(|| {
                vec![Span {
                    offsets: [0; 8],
                    group: usize::MAX,
                    len: first.entities().len(),
                }]
            });
    }
    let mut spans = Vec::new();
    'group: for left in first.runs() {
        let mut offsets = [0; 8];
        offsets[0] = left.start;
        for (i, c) in others.iter().enumerate() {
            let runs = c.runs();
            let Ok(idx) = runs.binary_search_by_key(&left.group, |r| r.group) else {
                continue 'group;
            };
            debug_assert_eq!(runs[idx].len, left.len);
            offsets[i + 1] = runs[idx].start;
        }
        spans.push(Span {
            offsets,
            group: left.group,
            len: left.len,
        });
    }
    Some(spans)
}

pub(super) fn candidates<const N: usize>(
    access: &[Access],
    cols: &[Option<Borrow<'_>>; N],
    since: u64,
) -> Option<Vec<usize>> {
    if since != 0 && access.iter().any(|a| a.change.is_some()) {
        // A fully rewritten input can use the normal packed join. Avoid
        // allocating one index per entity on a mass update or map load.
        let mut partial = false;
        for (i, term) in access.iter().enumerate() {
            if let Some(kind) = term.change {
                let Some(col) = &cols[i] else {
                    return Some(Vec::new());
                };
                let (last, ticks) = col.erased().ticks(kind);
                if last <= since {
                    return Some(Vec::new());
                }
                partial |= ticks.iter().any(|&tick| tick <= since);
            }
        }
        if partial {
            return Some(changed_positions(access, cols, since));
        }
    }
    if N == 1 {
        return None;
    }
    let plan = QueryPlan::choose(access, |i| {
        cols[i].as_ref().map_or(0, |c| c.erased().entities().len())
    });
    if plan.candidates == 0 {
        return Some(Vec::new());
    }
    if plan.driver == 0 {
        return None;
    }
    let lead = cols[0].as_ref()?.erased();
    let mut positions: Vec<_> = cols[plan.driver]
        .as_ref()?
        .erased()
        .entities()
        .iter()
        .filter_map(|&id| lead.position(id))
        .collect();
    if !positions.is_sorted() {
        positions.sort_unstable();
    }
    Some(positions)
}

// Scan the smallest required input and intersect revision filters
// before taking mutable borrows or scheduling row batches.
fn changed_positions<const N: usize>(
    access: &[Access],
    cols: &[Option<Borrow<'_>>; N],
    since: u64,
) -> Vec<usize> {
    let mut driver = 0;
    let mut cost = usize::MAX;
    for (i, term) in access.iter().enumerate().filter(|(_, a)| a.required) {
        let Some(col) = &cols[i] else {
            return vec![];
        };
        let col = col.erased();
        let len = col.entities().len();
        if len < cost || (len == cost && term.change.is_some()) {
            driver = i;
            cost = len;
        }
    }
    let (Some(lead), Some(source)) = (&cols[0], &cols[driver]) else {
        return vec![];
    };
    let source = source.erased();
    let mut positions = Vec::new();
    let ids = source.entities();
    if let Some(kind) = access[driver].change {
        let stamps = source.ticks(kind).1;
        let primary = lead.erased();
        for (start, part) in crate::storage::changed_blocks(stamps, source.change_index(), since) {
            for (j, &stamp) in part.iter().enumerate() {
                if stamp <= since {
                    continue;
                }
                if driver == 0 {
                    positions.push(start + j);
                } else if let Some(index) = primary.position(ids[start + j]) {
                    positions.push(index);
                }
            }
        }
    } else {
        positions.extend(ids.iter().filter_map(|&id| lead.erased().position(id)));
    }
    for (i, term) in access.iter().enumerate() {
        if i == driver {
            continue;
        }
        if let Some(kind) = term.change
            && let Some(col) = &cols[i]
        {
            let col = col.erased();
            let ticks = col.ticks(kind).1;
            let ids = lead.erased().entities();
            positions.retain(|&p| col.position(ids[p]).is_some_and(|j| ticks[j] > since));
        }
    }
    if driver != 0 && !positions.is_sorted() {
        positions.sort_unstable();
    }
    positions
}
