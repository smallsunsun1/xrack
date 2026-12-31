//! Context on either side of the focus, with stable destinations. The
//! diagram is a shortcut. The detail list includes every socket.
use super::*;

pub(super) enum Link {
    Output(u32, String),
    Node(Page, u32),
    Asset(String),
    Socket(usize),
    Tick(u64),
}
pub(super) type Neighbor = (String, Option<Link>);
impl Sheet {
    fn destination(&mut self, target: Link) -> i64 {
        let i = self.links.len();
        self.links.push(target);
        i as i64
    }
    pub(super) fn reference(&mut self, key: &str, detail: impl ToString, tone: u32, target: Link) {
        let id = self.destination(target);
        self.lines.push(PanelItem {
            topic: key.into(),
            id,
            ..item(0, "", detail.to_string(), true, tone)
        });
    }
    pub(super) fn diagram(&mut self, name: String, inputs: Vec<Neighbor>, outputs: Vec<Neighbor>) {
        self.preview = true;
        self.cards.push(FxCard {
            id: -1,
            x: 182.,
            y: 80.,
            height: 38.,
            title: name,
            active: true,
            tone: Color(MINT),
            ..Default::default()
        });
        for (side, neighbors) in [inputs, outputs].into_iter().enumerate() {
            let span = neighbors.len().min(4) as f32;
            let first = 99. - (span - 1.) * 22.;
            for (i, (title, target)) in neighbors.into_iter().take(4).enumerate() {
                let y = first + i as f32 * 44.;
                let (x, a, b, tone) = if side == 0 {
                    (8., [144., y], [182., 99.], BLUE)
                } else {
                    (368., [330., 99.], [368., y], PLUM)
                };
                connect(&mut self.overlay, a, b);
                self.dot(a, tone, 2.5);
                self.dot(b, tone, 2.5);
                let id = target.map_or(-1, |v| self.destination(v));
                self.cards.push(FxCard {
                    id,
                    x,
                    y: (y - 17.).into(),
                    height: 34.,
                    title,
                    tone: Color(tone),
                    ..Default::default()
                });
            }
        }
    }
}
impl Session {
    pub(super) fn follow(&mut self, id: usize) -> Result<()> {
        let tab = self.work.tab.ok_or("Open a production panel")?;
        let mut sheet = self.sheet(tab)?;
        if id >= sheet.links.len() {
            return Err("The selection changed".into());
        }
        match sheet.links.swap_remove(id) {
            Link::Asset(key) => {
                self.work.anchor = None;
                self.work.facet = 1;
                self.work.query.clear();
                self.relist()?;
                self.work.focus_key(&key)?;
            }
            Link::Node(p, key) => {
                if self.work.group_page.as_ref() != Some(&p) {
                    self.group_page(p)?;
                    self.work.return_to.clear();
                }
                self.work.query.clear();
                self.relist()?;
                self.work.focus_key(&key.to_string())?;
                self.work.mode = 0;
            }
            Link::Output(call, port) => {
                self.work.extra = port.clone();
                self.work.wire = Some(if port.is_empty() {
                    fx::Input::Socket(call)
                } else {
                    fx::Input::Output { call, port }
                });
                self.work.message = "armed".into();
            }
            Link::Socket(i) => self.work.mode = i,
            Link::Tick(t) => self.scrub_work(t)?,
        }
        Ok(())
    }
}
