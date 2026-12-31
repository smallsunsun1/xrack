use super::*;
use fx::{Input, Node, Operation};

fn called(n: &Node) -> Option<&str> {
    match &n.kind {
        Operation::Call { group, .. } | Operation::Include(group) => Some(group),
        _ => None,
    }
}
impl Session {
    pub(super) fn sync_graph(&mut self, prior: u64) -> Result<()> {
        if let Err(problem) = self.effect.synchronize() {
            if self.effect.doc.revision() != prior {
                self.effect.doc.undo()?;
                self.effect.synchronize()?;
            }
            return Err(problem);
        }
        Ok(())
    }
    fn group(&self) -> Result<&Page> {
        self.work
            .group_page
            .as_ref()
            .ok_or("Select a group or emitter page".into())
    }
    fn node(&self) -> Result<&Node> {
        let id = self.work.key()?.parse::<u32>().map_err(err)?;
        self.group()?
            .get(self.effect.doc.asset())?
            .nodes
            .iter()
            .find(|v| v.id == id)
            .ok_or("Unknown node".into())
    }
    fn checked_nodes(&self) -> Result<BTreeSet<u32>> {
        self.work
            .checked
            .iter()
            .map(|id| id.parse().map_err(err))
            .collect()
    }
    pub(super) fn group_page(&mut self, page: Page) -> Result<()> {
        let available = graph::pages(self.effect.doc.asset());
        let slot = available
            .iter()
            .position(|k| k == &page)
            .ok_or("Unknown graph page")?;
        self.effect.select(slot)?;
        self.work.group_page = Some(page);
        self.work.wire = None;
        self.work.focus = None;
        self.work.page = 0;
        self.work.mode = 0;
        self.work.checked.clear();
        self.work.query.clear();
        let n = (1..)
            .find(|n| {
                !self
                    .effect
                    .doc
                    .asset()
                    .subgraphs
                    .contains_key(&format!("expression-{n}"))
            })
            .ok_or("Too many groups")?;
        self.work.value = format!("expression-{n}");
        self.work.extra.clear();
        Ok(())
    }
    pub(super) fn reset_groups(&mut self) -> Result<()> {
        let page = self
            .work
            .group_page
            .as_ref()
            .filter(|v| v.get(self.effect.doc.asset()).is_ok())
            .cloned()
            .or_else(|| graph::pages(self.effect.doc.asset()).first().cloned())
            .ok_or("No graph stages")?;
        self.work.return_to.clear();
        self.group_page(page)
    }
    pub(super) fn group_rows(&self) -> Result<Vec<Row>> {
        let page = self.group()?;
        let g = page.get(self.effect.doc.asset())?;
        Ok(g.nodes
            .iter()
            .map(|n| {
                let note = self.effect.doc.annotation(page, n.id);
                let data = if !note.note.is_empty() {
                    note.note
                } else {
                    n.inputs
                        .iter()
                        .map(panel::binding)
                        .collect::<Vec<_>>()
                        .join("   ·   ")
                };
                let tone = if n.kind.writes() {
                    WARM
                } else if called(n).is_some() {
                    PLUM
                } else {
                    MINT
                };
                let users = g
                    .nodes
                    .iter()
                    .filter(|m| m.inputs.iter().any(|v| v.source() == Some(n.id)))
                    .count();
                Row::new(
                    n.id,
                    format!("#{}    {}", n.id, panel::title(&n.kind)),
                    data,
                    if g.result == Some(n.id) {
                        "OUT".into()
                    } else {
                        format!("{}  →  {users}", n.inputs.len())
                    },
                    tone,
                )
            })
            .collect())
    }

    fn outputs_for(
        &self,
        p: &Page,
        selection: &BTreeSet<u32>,
        main: u32,
    ) -> Result<BTreeMap<String, u32>> {
        if !self.work.multi_out {
            return Ok(BTreeMap::new());
        }
        let g = p.get(self.effect.doc.asset())?;
        let mut ports = BTreeMap::new();
        for &id in selection {
            if id == main {
                continue;
            }
            let consumers = g
                .nodes
                .iter()
                .filter(|n| n.inputs.iter().any(|pin| pin.source() == Some(id)))
                .collect::<Vec<_>>();
            if consumers.is_empty()
                || consumers.iter().any(|n| !selection.contains(&n.id))
                || g.outputs.values().any(|v| *v == id)
                || g.result == Some(id)
            {
                ports.insert(format!("out{id}"), id);
            }
        }
        Ok(ports)
    }
    pub(super) fn group_sheet(&self, s: &mut Sheet) -> Result<()> {
        let p = self.group()?;
        s.title = p.label();
        s.facet = "page".into();
        s.field = "name".into();
        s.extra = "pin".into();
        let node = self.node().ok();
        let selection = self.checked_nodes()?;
        let doc = &self.effect.doc;
        let mut valid = false;
        if let Some(n) = node {
            let g = p.get(doc.asset())?;
            s.shortcut("multi", self.work.multi_out);
            if self.work.wire.is_some() {
                s.shortcut("connect", true);
            } else {
                s.shortcut("arm", false);
            }
            if let Page::Group(_) = p
                && g.result.is_some()
            {
                s.shortcut("result", g.outputs.values().any(|&id| id == n.id));
            }
            if let Some(src) = &self.work.wire {
                s.line("armed", panel::binding(src), WARM);
            }
            if !n.kind.writes() {
                s.reference(
                    "primary",
                    format!("#{}", n.id),
                    MINT,
                    Link::Output(n.id, String::new()),
                );
            }
            if let Some(child) = called(n).and_then(|k| doc.asset().subgraphs.get(k)) {
                for k in child.outputs.keys() {
                    s.reference(
                        "result",
                        format!("#{}.{}", n.id, k),
                        PLUM,
                        Link::Output(n.id, k.clone()),
                    );
                }
            }
            for (k, id) in &g.outputs {
                s.reference(
                    "exposed",
                    format!("{k}    ←    #{id}"),
                    PLUM,
                    Link::Node(p.clone(), *id),
                );
            }

            s.subtitle = format!("#{}   ·   {}", n.id, panel::title(&n.kind));
            if !n.inputs.is_empty() {
                s.mode = "socket".into();
                let index = self.work.mode % n.inputs.len();
                for (i, input) in n.inputs.iter().enumerate() {
                    let label = called(n)
                        .and_then(|group| doc.asset().subgraphs.get(group))
                        .and_then(|g| g.arguments.get(i));
                    let prefix = label.map_or_else(|| format!("#{}", i + 1), |name| name.clone());
                    s.reference(
                        "socket",
                        format!("{prefix}     {}", panel::binding(input)),
                        if index == i { MINT } else { BLUE },
                        Link::Socket(i),
                    );
                }
            }
            if !selection.is_empty() {
                let outputs = self.outputs_for(p, &selection, n.id)?;
                for (name, id) in &outputs {
                    s.line("exposed", format!("{name}    ←    #{id}"), WARM);
                }
                match doc.extraction_with(p, &selection, n.id, &outputs) {
                    Ok((pins, shared)) => {
                        valid = true;
                        s.line("pins", pins.len(), MINT);
                        if !shared.is_empty() {
                            s.line("shared", format!("{shared:?}"), PLUM);
                        }
                    }
                    Err(e) => s.line("problem", e, WARM),
                }
            }
            if let Some(group) = called(n).or(if let Page::Group(k) = p {
                Some(k)
            } else {
                None
            }) {
                let calls = doc.callers(group)?;
                s.pair("uses", calls.len());
                for (page, id) in calls.iter().take(12) {
                    s.reference(
                        "parent",
                        format!("{}   #{id}", page.label()),
                        PLUM,
                        Link::Node(page.clone(), *id),
                    );
                }
            }
            let graph = p.get(doc.asset())?;

            let from = n
                .inputs
                .iter()
                .enumerate()
                .map(|(i, v)| match v {
                    Input::Output { call, .. } => {
                        (panel::binding(v), Some(Link::Node(p.clone(), *call)))
                    }
                    Input::Socket(id) => (
                        format!(
                            "{}   #{}",
                            graph
                                .nodes
                                .iter()
                                .find(|q| q.id == *id)
                                .map_or_else(String::new, |q| panel::title(&q.kind)),
                            id
                        ),
                        Some(Link::Node(p.clone(), *id)),
                    ),
                    _ => (panel::binding(v), Some(Link::Socket(i))),
                })
                .collect();
            let mut to = vec![];
            for other in graph
                .nodes
                .iter()
                .filter(|m| m.inputs.iter().any(|v| v.source() == Some(n.id)))
            {
                let name = format!("#{}   {}", other.id, panel::title(&other.kind));
                s.reference("consumer", &name, PLUM, Link::Node(p.clone(), other.id));
                to.push((name, Some(Link::Node(p.clone(), other.id))));
            }
            s.diagram(format!("#{}   {}", n.id, panel::title(&n.kind)), from, to);
        }
        s.action("extract", valid);
        s.action("enter", node.and_then(called).is_some());
        s.action(
            "inline",
            node.is_some_and(|v| matches!(v.kind, Operation::Call { .. })),
        );
        s.action(
            "back",
            !self.work.return_to.is_empty() || matches!(p, Page::Group(_)),
        );
        s.action(
            "expose",
            matches!(p, Page::Group(_)) && node.is_some_and(|v| !v.inputs.is_empty()),
        );
        s.action("locate", node.is_some());
        Ok(())
    }
    pub(super) fn edit_groups(&mut self, op: &str) -> Result<()> {
        let p = self.group()?.clone();
        if op == "work-facet" {
            let pages = graph::pages(self.effect.doc.asset());
            let i = pages.iter().position(|q| q == &p).ok_or("Missing page")?;
            self.work.return_to.clear();
            let next = (1..=pages.len())
                .map(|n| &pages[(i + n) % pages.len()])
                .find(|v| {
                    v.get(self.effect.doc.asset())
                        .is_ok_and(|g| !g.nodes.is_empty())
                })
                .ok_or("No expression nodes")?;
            return self.group_page(next.clone());
        }
        if op == "work-back" {
            let (parent, id) = if let Some(mark) = self.work.return_to.pop() {
                mark
            } else if let Page::Group(group) = &p {
                self.effect
                    .doc
                    .callers(group)?
                    .into_iter()
                    .next()
                    .ok_or("No callers")?
            } else {
                return Err("No parent page".into());
            };
            self.group_page(parent)?;
            self.relist()?;
            self.work.focus_key(&id.to_string())?;
            return Ok(());
        }
        let n = self.node()?.clone();
        let slot = self.work.mode % n.inputs.len().max(1);
        let prior = self.effect.doc.revision();
        match op {
            "work-multi" => {
                self.work.multi_out = !self.work.multi_out;
                return Ok(());
            }
            "work-arm" | "work-port" => {
                if n.kind.writes() {
                    return Err("Choose a node with a value".into());
                }
                let name = self.work.extra.trim();
                let input = if op == "work-port" || (!name.is_empty() && called(&n).is_some()) {
                    let group = called(&n).ok_or("Choose a group call")?;
                    if !self.effect.doc.asset().subgraphs[group]
                        .outputs
                        .contains_key(name)
                    {
                        return Err("Choose a named result on this call".into());
                    }
                    Input::Output {
                        call: n.id,
                        port: name.into(),
                    }
                } else {
                    Input::Socket(n.id)
                };
                self.work.wire = Some(input);
                self.work.message = "armed".into();
                return Ok(());
            }
            "work-connect" => {
                let source = self.work.wire.clone().ok_or("Choose a source pin")?;
                if n.id == source.source().unwrap_or_default() {
                    self.work.wire = None;
                    return Ok(());
                }
                self.effect.doc.connect(&p, n.id, slot, source)?;
                self.work.wire = None;
            }
            "work-result" => {
                let Page::Group(group) = &p else {
                    return Err("Enter a pure group first".into());
                };
                let key = self.work.extra.trim();
                let g = p.get(self.effect.doc.asset())?;
                if let Some((old, _)) = g.outputs.iter().find(|(_, v)| **v == n.id) {
                    let old = old.clone();
                    if key.is_empty() {
                        self.effect.doc.result_pin(group, &old, None)?;
                    } else {
                        self.effect.doc.rename_output(group, &old, key)?;
                    }
                } else {
                    let key = if key.is_empty() {
                        format!("out{}", n.id)
                    } else {
                        key.to_string()
                    };
                    if g.outputs.contains_key(&key) {
                        return Err("Output name is already in use".into());
                    }
                    self.effect.doc.result_pin(group, &key, Some(n.id))?;
                }
                self.work.extra.clear();
            }
            "work-mode" => {
                self.work.mode = (slot + 1) % n.inputs.len().max(1);
                return Ok(());
            }

            "work-tree" => {
                let ids = self.effect.doc.inputs(&p, n.id)?;
                self.work.checked = ids.iter().map(u32::to_string).collect();
                return Ok(());
            }
            "work-extract" => {
                let selected = self.checked_nodes()?;
                let extra = self.outputs_for(&p, &selected, n.id)?;
                self.effect
                    .doc
                    .extract_outputs(&p, &selected, n.id, &self.work.value, &extra)?;
                self.work.checked = [n.id.to_string()].into();
            }
            "work-enter" => {
                let name = called(&n).ok_or("Choose a group call")?;
                self.group_page(Page::Group(name.to_owned()))?;
                self.work.return_to.push((p, n.id));
                return Ok(());
            }
            "work-inline" => {
                let ids = self.effect.doc.inline_call(&p, n.id)?;
                self.work.checked = ids.iter().map(u32::to_string).collect();
            }
            "work-expose" => {
                let Page::Group(k) = &p else {
                    return Err("Open a group first".into());
                };
                if let Some(Input::Argument(arg)) = n.inputs.get(slot) {
                    let index = p
                        .get(self.effect.doc.asset())?
                        .arguments
                        .iter()
                        .position(|v| v == arg)
                        .ok_or("Unknown group pin")?;
                    self.effect.doc.rename_pin(k, index, &self.work.extra)?;
                } else {
                    self.effect.doc.expose(k, n.id, slot, &self.work.extra)?;
                }
            }
            "work-locate" => {
                self.effect.selected = n.id;
                self.effect.selection = self.checked_nodes()?;
                self.effect.multiple = !self.effect.selection.is_empty();
                self.effect.links = false;
                self.inspect = false;
                return self.close_work();
            }
            _ => return Err("Unknown group command".into()),
        }
        self.sync_graph(prior)?;
        self.effect.page = graph::pages(self.effect.doc.asset())
            .iter()
            .position(|v| v == &p)
            .ok_or("Missing parent page")?;
        self.effect.selected = n.id;
        self.effect.selection = self.checked_nodes()?;
        self.effect.multiple = !self.effect.selection.is_empty();
        self.work.message = "applied".into();
        Ok(())
    }
}
