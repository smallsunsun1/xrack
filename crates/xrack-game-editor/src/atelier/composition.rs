//! Rewrites are checked against the evaluation order used by the compiler.
//! A pure expression can still read a mutable particle lane.
use super::Result;
use std::collections::{BTreeMap, BTreeSet};
use xrack_game::vfx::*;

fn epochs(g: &Graph) -> Result<BTreeMap<u32, usize>> {
    fn visit(
        id: u32,
        nodes: &BTreeMap<u32, &Node>,
        times: &mut BTreeMap<u32, usize>,
        writes: &mut usize,
    ) -> Result<()> {
        if let Some(t) = times.get(&id) {
            return if *t == usize::MAX {
                Err("Cycle in effect wires".into())
            } else {
                Ok(())
            };
        }
        let n = nodes.get(&id).ok_or("Missing expression input")?;
        times.insert(id, usize::MAX);
        for input in &n.inputs {
            if let Some(from) = input.source() {
                visit(from, nodes, times, writes)?;
            }
        }
        times.insert(id, *writes);
        if n.kind.writes() {
            *writes += 1;
        }
        Ok(())
    }
    let nodes = g.nodes.iter().map(|n| (n.id, n)).collect();
    let mut times = BTreeMap::new();
    let mut writes = 0;
    for n in &g.nodes {
        visit(n.id, &nodes, &mut times, &mut writes)?;
    }
    Ok(times)
}
fn check_order(before: &Graph, after: &Graph, group: &BTreeSet<u32>, output: u32) -> Result<()> {
    let pre = epochs(before)?;
    let post = epochs(after)?;
    let t = *pre.get(&output).ok_or("Unknown result")?;
    if pre.iter().any(|(id, v)| {
        if group.contains(id) {
            *v != t
        } else {
            post.get(id) != Some(v)
        }
    }) || post
        .iter()
        .any(|(id, v)| (!pre.contains_key(id) || *id == output) && *v != t)
    {
        return Err("Selection would move a read across a particle write. Keep that input on the parent page.".into());
    }
    Ok(())
}
pub(super) struct Fold {
    pub parent: Graph,
    pub child: Graph,
    pub shared: BTreeSet<u32>,
}
fn ancestors(g: &Graph, seeds: &BTreeSet<u32>, allowed: &BTreeSet<u32>) -> BTreeSet<u32> {
    let mut seen = seeds.clone();
    loop {
        let last = seen.len();
        for n in &g.nodes {
            if seen.contains(&n.id) {
                for v in &n.inputs {
                    if let Some(k) = v.source()
                        && allowed.contains(&k)
                    {
                        seen.insert(k);
                    }
                }
            }
        }
        if seen.len() == last {
            return seen;
        }
    }
}

pub(super) fn tree(graph: &Graph, output: u32) -> Result<BTreeSet<u32>> {
    let times = epochs(graph)?;
    let t = times.get(&output).ok_or("Choose a result node")?;
    let allowed = graph
        .nodes
        .iter()
        .filter(|n| !n.kind.writes() && times.get(&n.id) == Some(t))
        .map(|n| n.id)
        .collect::<BTreeSet<_>>();
    if !allowed.contains(&output) {
        return Err("Choose an expression with an output".into());
    }
    Ok(ancestors(graph, &[output].into(), &allowed))
}

pub(super) fn fold(
    source: &Graph,
    selected: &BTreeSet<u32>,
    output: u32,
    name: &str,
    extra: &BTreeMap<String, u32>,
) -> Result<Fold> {
    if !selected.contains(&output)
        || selected.is_empty()
        || source
            .nodes
            .iter()
            .filter(|n| selected.contains(&n.id) && !n.kind.writes())
            .count()
            != selected.len()
    {
        return Err("Select pure expressions and their result".into());
    }

    let outputs: BTreeSet<_> = extra.values().copied().chain([output]).collect();
    if outputs.len() != extra.len() + 1
        || extra.len() >= MAX_OUTPUTS
        || !outputs.is_subset(selected)
    {
        return Err("Choose distinct selected outputs, up to sixteen per group".into());
    }
    if ancestors(source, &outputs, selected) != *selected {
        return Err("Each selected expression must feed a result".into());
    }
    let mut shared = BTreeSet::new();
    let external: BTreeSet<_> = source
        .result
        .into_iter()
        .chain(source.outputs.values().copied())
        .collect();
    for k in external.intersection(selected) {
        if !outputs.contains(k) {
            shared.insert(*k);
        }
    }
    // A selected call may feed the parent through one or several named
    // results. Route each distinct pin once inside the new definition.
    let mut forwarded = BTreeSet::new();
    for n in source.nodes.iter().filter(|n| !selected.contains(&n.id)) {
        for v in &n.inputs {
            if let Some(k) = v.source()
                && selected.contains(&k)
            {
                if !outputs.contains(&k) {
                    shared.insert(k);
                } else if let Input::Output { port, .. } = v {
                    forwarded.insert((k, port.clone()));
                }
            }
        }
    }
    let shared = ancestors(source, &shared, selected);
    if !shared.is_disjoint(&outputs) {
        return Err("Expose the shared consumer as an output too".into());
    }
    let members: BTreeSet<_> = selected.difference(&shared).copied().collect();
    let mut child = Graph {
        result: Some(output),
        outputs: extra.clone(),
        ..Default::default()
    };
    let mut pins = Vec::new();
    for n in source.nodes.iter().filter(|n| members.contains(&n.id)) {
        let mut copy = n.clone();
        for v in &mut copy.inputs {
            if matches!(v, Input::Argument(_)) || v.source().is_some_and(|k| !members.contains(&k))
            {
                let pin = pins.iter().position(|p| p == v).unwrap_or_else(|| {
                    pins.push(v.clone());
                    child.arguments.push(format!("arg{}", pins.len()));
                    pins.len() - 1
                });
                *v = Input::Argument(child.arguments[pin].clone());
            }
        }
        child.nodes.push(copy);
    }
    if pins.len() > MAX_ARGUMENTS {
        return Err(format!("Groups accept at most {MAX_ARGUMENTS} pins"));
    }
    let mut parent = source.clone();
    parent
        .nodes
        .retain(|n| !members.contains(&n.id) || n.id == output || external.contains(&n.id));

    if child.outputs.len() + forwarded.len() >= MAX_OUTPUTS
        || child.nodes.len() + forwarded.len() > MAX_NODES
    {
        return Err("Forwarding the connected pins would exceed the group budget".into());
    }
    let mut last = source.nodes.iter().map(|n| n.id).max().unwrap_or_default();
    let mut routes = BTreeMap::new();
    for (k, port) in forwarded {
        let label = if !child.outputs.contains_key(&port) {
            port.clone()
        } else {
            (1..=MAX_OUTPUTS)
                .map(|i| format!("out{k}_{i}"))
                .find(|s| !child.outputs.contains_key(s))
                .ok_or("No available result name")?
        };
        last = last.checked_add(1).ok_or("Node ID limit")?;
        child.nodes.push(Node {
            id: last,
            kind: Operation::Pass,
            inputs: vec![Input::Output {
                call: k,
                port: port.clone(),
            }],
        });
        child.outputs.insert(label.clone(), last);
        routes.insert((k, port), label);
    }
    for n in &mut parent.nodes {
        if members.contains(&n.id) {
            continue;
        }
        for input in &mut n.inputs {
            if let Input::Output { call, port } = input
                && let Some(target) = routes.get(&(*call, port.clone()))
            {
                *call = output;
                port.clone_from(target);
            }
        }
    }
    for n in &mut parent.nodes {
        if n.id == output {
            continue;
        }
        for (port, &id) in extra {
            let redirect = Input::Output {
                call: output,
                port: port.clone(),
            };
            if id == n.id {
                n.kind = Operation::Pass;
                n.inputs = vec![redirect];
                break;
            }
            for v in &mut n.inputs {
                if *v == Input::Socket(id) {
                    *v = redirect.clone();
                }
            }
        }
    }

    let call = parent
        .nodes
        .iter_mut()
        .find(|n| n.id == output)
        .ok_or("Missing result")?;
    call.kind = Operation::Call {
        group: name.into(),
        sockets: pins.len() as u8,
    };
    call.inputs = pins;
    check_order(source, &parent, &members, output)?;
    Ok(Fold {
        parent,
        child,
        shared,
    })
}

pub(super) fn expand(
    source: &Graph,
    call_id: u32,
    child: &Graph,
) -> Result<(Graph, BTreeMap<u32, u32>)> {
    let slot = source
        .nodes
        .iter()
        .position(|n| n.id == call_id)
        .ok_or("Missing call")?;
    let call = &source.nodes[slot];
    let result = child
        .result
        .ok_or("Only expression groups can be expanded")?;
    if child.arguments.len() != call.inputs.len() {
        return Err("Changed subgraph signature".into());
    }
    let mut last = source.nodes.iter().map(|n| n.id).max().unwrap_or(0);
    let mut ids = BTreeMap::new();
    for n in &child.nodes {
        let id = if n.id == result {
            call_id
        } else {
            last = last.checked_add(1).ok_or("Node ID limit")?;
            last
        };
        ids.insert(n.id, id);
    }
    let mut body = child.nodes.clone();
    for n in &mut body {
        n.id = ids[&n.id];
        for v in &mut n.inputs {
            match v {
                Input::Argument(pin) => {
                    let i = child
                        .arguments
                        .iter()
                        .position(|k| k == pin)
                        .ok_or("Unknown group pin")?;
                    *v = call.inputs[i].clone();
                }
                Input::Socket(k) | Input::Output { call: k, .. } => {
                    *k = *ids.get(k).ok_or("Dangling group wire")?
                }
                _ => {}
            }
        }
    }
    let mut parent = source.clone();

    for n in &mut parent.nodes {
        for input in &mut n.inputs {
            if let Input::Output { call, port } = input
                && *call == call_id
            {
                let old = *child.outputs.get(port).ok_or("Missing named output")?;
                *input = Input::Socket(*ids.get(&old).ok_or("Missing result producer")?);
            }
        }
    }
    parent.nodes.splice(slot..=slot, body);
    check_order(source, &parent, &BTreeSet::new(), call_id)?;
    Ok((parent, ids))
}
