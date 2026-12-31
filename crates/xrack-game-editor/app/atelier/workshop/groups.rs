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
                    .filter(|m| m.inputs.contains(&Input::Socket(n.id)))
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
                match doc.extraction(p, &selection, n.id) {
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
                .filter(|m| m.inputs.contains(&Input::Socket(n.id)))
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
                self.effect
                    .doc
                    .extract(&p, &selected, n.id, &self.work.value)?;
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
