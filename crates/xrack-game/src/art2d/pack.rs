use super::*;
use std::collections::BTreeSet;
pub type FrameKey = String;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub at: Point,
    pub rotation: f32,
}
#[derive(Clone, Debug)]
pub struct SpriteInput {
    pub key: FrameKey,
    pub image: Image,
    pub pivot: Point,
    pub sockets: BTreeMap<String, Attachment>,
    pub collision: Option<Vec<Contour>>,
}
impl SpriteInput {
    pub fn centered(key: impl Into<String>, image: Image) -> Self {
        Self {
            key: key.into(),
            pivot: image.size().map(|d| d as f32 * 0.5),
            image,
            sockets: BTreeMap::new(),
            collision: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub page: u32,
    /// Pixel rectangle after packing. Coordinates for pivot, sockets and
    /// collision stay in the unrotated, untrimmed image.
    pub rect: [u32; 4],
    pub size: [u32; 2],
    pub trim: [u32; 2],
    pub rotated: bool,
    pub pivot: Point,
    pub sockets: BTreeMap<String, Attachment>,
    pub collision: Vec<Contour>,
    /// Authored in normalized coordinates of the original source frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silhouette: Vec<Contour>,
}
impl Frame {
    pub fn source_size(&self) -> [u32; 2] {
        if self.rotated {
            [self.rect[3], self.rect[2]]
        } else {
            [self.rect[2], self.rect[3]]
        }
    }
    pub fn uv(&self, p: Point, page: [u32; 2]) -> Point {
        let local = sub(p, self.trim.map(|v| v as f32));
        let coord = if self.rotated {
            [self.rect[2] as f32 - local[1], local[0]]
        } else {
            local
        };
        std::array::from_fn(|i| (self.rect[i] as f32 + coord[i]) / page[i] as f32)
    }
    pub fn mesh(&self, page: [u32; 2]) -> Mesh {
        let [x, y] = self.trim;
        let [w, h] = self.source_size();
        let corners = [[x, y], [x + w, y], [x, y + h], [x + w, y + h]].map(|p| p.map(|v| v as f32));
        Mesh {
            points: corners.iter().map(|&p| sub(p, self.pivot)).collect(),
            uv: corners.iter().map(|&v| self.uv(v, page)).collect(),
            indices: vec![0, 1, 2, 2, 1, 3],
        }
    }
    pub fn socket(&self, name: &str, world: Transform) -> Option<Transform> {
        let socket = self.sockets.get(name)?;
        Some(Transform::trs(sub(socket.at, self.pivot), socket.rotation, [1.; 2]).then(world))
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AtlasSettings {
    pub side: u32,
    pub padding: u32,
    pub rotate: bool,
    pub trim: bool,
    pub threshold: u8,
    pub max_pages: u32,
}
impl Default for AtlasSettings {
    fn default() -> Self {
        Self {
            side: 2048,
            padding: 2,
            rotate: true,
            trim: true,
            threshold: 0,
            max_pages: 16,
        }
    }
}
#[derive(Clone, Debug)]
pub struct AtlasPage {
    pub pixels: Image,
}
#[derive(Clone, Debug)]
pub struct Atlas {
    pub pages: Vec<AtlasPage>,
    pub frames: BTreeMap<FrameKey, Frame>,
}
type Rect = [u32; 4];
fn crop(input: &SpriteInput, threshold: u8) -> Rect {
    let [w, h] = input.image.size();
    let mut lo = [w, h];
    let mut hi = [0, 0];
    for (i, c) in input.image.pixels().as_chunks::<4>().0.iter().enumerate() {
        if c[3] > threshold {
            let [x, y] = [i as u32 % w, i as u32 / w];
            lo = [lo[0].min(x), lo[1].min(y)];
            hi = [hi[0].max(x + 1), hi[1].max(y + 1)]
        }
    }
    if lo[0] >= hi[0] {
        [0, 0, 1, 1]
    } else {
        [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]]
    }
}
#[derive(Debug)]
struct Page {
    free: Vec<Rect>,
    size: [u32; 2],
}
impl Page {
    fn empty(side: u32) -> Self {
        Self {
            free: vec![[0, 0, side, side]],
            size: [0, 0],
        }
    }
    fn fit(&self, w: u32, h: u32, rotation: bool) -> Option<(u32, u32, usize, bool)> {
        self.free
            .iter()
            .enumerate()
            .flat_map(|(i, &[_, _, a, b])| {
                [(w, h, false), (h, w, true)]
                    .into_iter()
                    .filter_map(move |(w, h, r)| {
                        if w > a || h > b || r && !rotation {
                            return None;
                        }
                        Some(((a - w).min(b - h), (a - w).max(b - h), i, r))
                    })
            })
            .min()
    }
    fn insert(&mut self, id: usize, w: u32, h: u32) -> [u32; 2] {
        let [x, y, a, b] = self.free.swap_remove(id);
        let mut push = |r: Rect| {
            if r[2] > 0 && r[3] > 0 {
                self.free.push(r)
            }
        };
        if a - w > b - h {
            push([x + w, y, a - w, b]);
            push([x, y + h, w, b - h]);
        } else {
            push([x + w, y, a - w, h]);
            push([x, y + h, a, b - h]);
        }
        self.size = [self.size[0].max(x + w), self.size[1].max(y + h)];
        [x, y]
    }
}
impl Atlas {
    pub fn pack(inputs: &[SpriteInput], options: AtlasSettings) -> Result<Self> {
        let AtlasSettings {
            side,
            padding: pad,
            trim,
            rotate,
            threshold,
            max_pages,
        } = options;
        require(
            !inputs.is_empty()
                && inputs.len() <= 8192
                && side > 0
                && side <= 4096
                && pad <= 64
                && max_pages > 0
                && max_pages <= 64,
            "Invalid sprite packing settings",
        )?;
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        for src in inputs {
            require(
                !src.key.is_empty()
                    && src.key.len() <= 512
                    && seen.insert(src.key.as_str())
                    && valid(src.pivot)
                    && src
                        .sockets
                        .values()
                        .all(|a| valid(a.at) && a.rotation.is_finite()),
                "Invalid frame, duplicate key or invalid pivot",
            )?;
            let [w, h] = src.image.size();
            let rect = if trim {
                crop(src, threshold)
            } else {
                [0, 0, w, h]
            };
            order.push((src, rect));
        }
        order.sort_by(|(a, x), (b, y)| {
            y[2].max(y[3])
                .cmp(&x[2].max(x[3]))
                .then_with(|| (y[2] * y[3]).cmp(&(x[2] * x[3])))
                .then_with(|| a.key.cmp(&b.key))
        });
        let mut pages: Vec<Page> = Vec::new();
        let mut frames = BTreeMap::new();
        for (src, [tx, ty, width, height]) in order {
            let w = width + 2 * pad;
            let h = height + 2 * pad;
            require(
                w.max(h) <= side,
                "Sprite and padding do not fit the target page",
            )?;
            let fit = pages
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.fit(w, h, rotate).map(|choice| (choice, i)))
                .min();
            let (id, slot, rotated) = if let Some(((_, _, slot, rotated), i)) = fit {
                (i, slot, rotated)
            } else {
                require(
                    pages.len() < max_pages as usize,
                    "Sprite atlas page budget exceeded",
                )?;
                pages.push(Page::empty(side));
                (pages.len() - 1, 0, false)
            };
            let (w, h) = if rotated { (h, w) } else { (w, h) };
            let [x, y] = pages[id].insert(slot, w, h);
            let collision = if let Some(paths) = src.collision.as_ref() {
                for path in paths {
                    path.validate()?;
                }
                paths.clone()
            } else {
                contours(&src.image, threshold)?
            };
            frames.insert(
                src.key.clone(),
                Frame {
                    page: id as u32,
                    rect: [x + pad, y + pad, w - 2 * pad, h - 2 * pad],
                    size: src.image.size(),
                    trim: [tx, ty],
                    rotated,
                    pivot: src.pivot,
                    sockets: src.sockets.clone(),
                    collision,
                    silhouette: Vec::new(),
                },
            );
        }
        let total: u64 = pages
            .iter()
            .map(|p| u64::from(p.size[0]) * u64::from(p.size[1]))
            .sum();
        require(total <= 64 * 1024 * 1024, "Atlas pixel budget exceeded")?;
        let mut pages = pages
            .into_iter()
            .map(|p| {
                Ok(AtlasPage {
                    pixels: Image::blank(p.size)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        for src in inputs {
            let f = &frames[&src.key];
            let image = &mut pages[f.page as usize].pixels;
            let [x, y, w, h] = f.rect;
            for j in 0..h + 2 * pad {
                for i in 0..w + 2 * pad {
                    let a = i.saturating_sub(pad).min(w - 1);
                    let b = j.saturating_sub(pad).min(h - 1);
                    let (u, v) = if f.rotated { (b, w - 1 - a) } else { (a, b) };
                    image.put(
                        [x + i - pad, y + j - pad],
                        src.image.get([f.trim[0] + u, f.trim[1] + v]),
                    );
                }
            }
        }
        Ok(Self { pages, frames })
    }
    pub fn mesh(&self, key: &str) -> Option<Mesh> {
        let f = self.frames.get(key)?;
        Some(f.mesh(self.pages.get(f.page as usize)?.pixels.size()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub bone: String,
    pub socket: Option<String>,
    pub default: String,
    pub variants: BTreeMap<String, FrameKey>,
    pub order: i32,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Library {
    pub slots: BTreeMap<String, Slot>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Costume {
    pub selection: BTreeMap<String, String>,
}
/// Named costume configurations for one skinned source layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wardrobe {
    pub library: Library,
    pub looks: BTreeMap<String, Costume>,
    pub active: Option<String>,
}
impl Wardrobe {
    pub fn costume(&self, name: Option<&str>) -> Result<Costume> {
        if let Some(key) = name.or(self.active.as_deref()) {
            return self
                .looks
                .get(key)
                .cloned()
                .ok_or_else(|| format!("Unknown outfit '{key}'"));
        }
        Ok(Costume::default())
    }
    pub fn validate(&self, frames: &BTreeMap<String, Frame>, rig: &Skin) -> Result<()> {
        require(
            self.library.slots.len() <= 512 && self.looks.len() <= 256,
            "Excessive wardrobe size",
        )?;
        self.library.validate_frames(frames, rig)?;
        self.costume(None)?;
        for (name, look) in &self.looks {
            require(!name.is_empty(), "Empty costume name")?;
            self.library
                .dress(&mut Costume::default(), look.selection.clone())?;
        }
        Ok(())
    }
}
impl Library {
    pub fn validate(&self, atlas: &Atlas, rig: &Skin) -> Result<()> {
        self.validate_frames(&atlas.frames, rig)
    }
    fn validate_frames(&self, frames: &BTreeMap<String, Frame>, rig: &Skin) -> Result<()> {
        for (name, slot) in &self.slots {
            require(
                !name.is_empty()
                    && slot.variants.contains_key(&slot.default)
                    && rig.joints.iter().any(|j| j.name == slot.bone),
                "Slot has no default or attachment bone",
            )?;
            for key in slot.variants.values() {
                let frame = frames
                    .get(key)
                    .ok_or_else(|| format!("Missing frame '{key}'"))?;
                require(
                    slot.socket
                        .as_ref()
                        .is_none_or(|s| frame.sockets.contains_key(s)),
                    "Missing sprite attachment socket",
                )?;
            }
        }
        Ok(())
    }
    pub fn dress(
        &self,
        costume: &mut Costume,
        changes: impl IntoIterator<Item = (String, String)>,
    ) -> Result<()> {
        let mut selection = costume.selection.clone();
        for (k, v) in changes {
            let slot = self
                .slots
                .get(&k)
                .ok_or_else(|| format!("Unknown slot '{k}'"))?;
            require(slot.variants.contains_key(&v), "Unknown costume variant")?;
            selection.insert(k, v);
        }
        costume.selection = selection;
        Ok(())
    }
    pub fn resolve<'a>(&'a self, costume: &Costume, slot: &str) -> Option<&'a str> {
        let s = self.slots.get(slot)?;
        s.variants
            .get(costume.selection.get(slot).unwrap_or(&s.default))
            .map(String::as_str)
    }
    pub fn attachments<'a>(
        &'a self,
        atlas: &Atlas,
        costume: &Costume,
        rig: &Skin,
        pose: &Pose,
    ) -> Result<Vec<(i32, &'a str, Transform)>> {
        self.validate(atlas, rig)?;
        let mut out = vec![];
        for (name, slot) in &self.slots {
            let key = self
                .resolve(costume, name)
                .ok_or("Invalid wardrobe selection")?;
            let f = &atlas.frames[key];
            let i = rig
                .joints
                .iter()
                .position(|j| j.name == slot.bone)
                .ok_or("Unknown attachment bone")?;
            let mut world = *pose.world.get(i).ok_or("Missing attachment pose")?;
            if let Some(s) = &slot.socket {
                let socket = f
                    .socket(s, Transform::default())
                    .and_then(Transform::inverse)
                    .ok_or("Invalid attachment transform")?;
                world = socket.then(world);
            }
            out.push((slot.order, key, world));
        }
        out.sort_by_key(|e| e.0);
        Ok(out)
    }
}
