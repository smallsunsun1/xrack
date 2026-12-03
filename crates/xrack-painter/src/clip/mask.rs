//! Clips that are no box, as coverage masks: one byte a pixel over the
//! clip's bounds, rasterized on the CPU ([`coverage`](super::coverage)),
//! kept as an image and read by the fragment shader of each draw under the
//! clip. A mask is found again by its outline - the children's points to a
//! 256th of a pixel, counted from the mask's corner - so a clip that has
//! moved by whole pixels costs its flattening and a lookup, and one that is
//! asked for bit for bit as before ([`ClipMasks::asked`]) not even that.

use std::{
    cell::Cell,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    rc::{Rc, Weak},
    sync::Arc,
};

use super::coverage::{self, Coverage, SUBPIXELS};
use super::intersection;
use crate::{FillRule, ImageId, geometry::Bounds};

/// A map keyed by a mask's outline or a request for one: words, a few
/// kilobytes of them, hashed eight bytes at a time as rustc's FxHasher does.
/// std's SipHash took a twentieth of the cycles of a frame whose thin fills
/// move; these keys come from the scene's paths, which nothing picks to
/// collide.
pub(crate) type WordMap<K, V> = HashMap<K, V, BuildHasherDefault<WordHasher>>;

#[derive(Default)]
pub(crate) struct WordHasher(u64);

impl WordHasher {
    fn add(&mut self, word: u64) {
        self.0 = self
            .0
            .wrapping_add(word)
            .wrapping_mul(0xf135_7aea_2e62_a9c5);
    }
}

impl Hasher for WordHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut words = bytes.chunks_exact(8);
        for word in &mut words {
            self.add(u64::from_le_bytes(word.try_into().unwrap_or_default()));
        }
        let rest = words.remainder();
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.add(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

/// What identifies a mask: its size, the mask around it that it was cut by
/// and where in it, and each child's fill rule and contours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct MaskKey {
    size: [u32; 2],
    parent: Option<(u64, [i32; 2])>,
    outline: Arc<[i32]>,
    intersections: Vec<Vec<i32>>,
    resolve_winding: bool,
    transposed: bool,
}

/// A path clip's quantized device outline, independent of its mask texture.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceClipPath {
    outline: Arc<[i32]>,
    origin: [i32; 2],
    size: [u32; 2],
}

impl DeviceClipPath {
    pub fn bounds(&self) -> [f32; 4] {
        [
            self.origin[0] as f32,
            self.origin[1] as f32,
            self.size[0] as f32,
            self.size[1] as f32,
        ]
    }

    pub fn translated(mut self, offset: [f32; 2]) -> Self {
        self.origin = [
            self.origin[0].saturating_add(offset[0].round() as i32),
            self.origin[1].saturating_add(offset[1].round() as i32),
        ];
        self
    }

    pub(super) fn outline(&self) -> Option<MaskOutline> {
        MaskKey::decode_outline(&self.outline, self.origin)
    }
}

/// A single convex contour retained by a clip mask, in device coordinates.
pub(crate) struct ConvexClip {
    points: Vec<[f64; 2]>,
    pub(crate) bounds: Bounds,
    winding: f64,
}

impl ConvexClip {
    fn sides(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        self.points
            .iter()
            .copied()
            .zip(self.points.iter().copied().cycle().skip(1))
    }

    fn distance(&self, from: [f64; 2], to: [f64; 2], [x, y]: [f32; 2]) -> f64 {
        self.winding
            * ((to[0] - from[0]) * (f64::from(y) - from[1])
                - (to[1] - from[1]) * (f64::from(x) - from[0]))
    }

    pub(crate) fn holds(&self, b: Bounds) -> bool {
        let corners = [
            [b.minx, b.miny],
            [b.maxx, b.miny],
            [b.maxx, b.maxy],
            [b.minx, b.maxy],
        ];
        self.sides().all(|(from, to)| {
            corners
                .into_iter()
                .all(|point| self.distance(from, to, point) >= 0.0)
        })
    }

    pub(crate) fn cut_outline(&self, mut contour: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
        let mut kept = Vec::with_capacity(contour.len() + 1);
        for (from, to) in self.sides() {
            let Some(&last) = contour.last() else {
                break;
            };
            kept.clear();
            let mut prev = last;
            let mut prev_distance = self.distance(from, to, prev);
            for &point in &contour {
                let distance = self.distance(from, to, point);
                if (prev_distance >= 0.0) != (distance >= 0.0) {
                    let fraction = prev_distance / (prev_distance - distance);
                    kept.push(std::array::from_fn(|axis| {
                        let a = f64::from(prev[axis]);
                        ((f64::from(point[axis]) - a).mul_add(fraction, a)) as f32
                    }));
                }
                if distance >= 0.0 {
                    kept.push(point);
                }
                prev = point;
                prev_distance = distance;
            }
            std::mem::swap(&mut contour, &mut kept);
        }
        contour
    }
}

/// The outlines of a clip in the making: every child's contours in device
/// pixels, and the box around them all.
#[derive(Debug)]
pub(crate) struct MaskOutline {
    pub(super) children: Vec<(FillRule, Vec<Vec<[f32; 2]>>)>,
    bounds: [f32; 4],
}

impl Default for MaskOutline {
    fn default() -> Self {
        Self {
            children: Vec::new(),
            bounds: [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
        }
    }
}

impl MaskOutline {
    pub(super) fn bounds(&self) -> Bounds {
        let [minx, miny, maxx, maxy] = self.bounds;
        Bounds {
            minx,
            miny,
            maxx,
            maxy,
        }
    }

    /// Adds a child: the contours of one path, filled by its own rule.
    pub(crate) fn child(&mut self, rule: FillRule, contours: impl Iterator<Item = Vec<[f32; 2]>>) {
        let contours: Vec<Vec<[f32; 2]>> = contours.filter(|contour| contour.len() > 2).collect();
        for &[x, y] in contours.iter().flatten() {
            if x.is_finite() && y.is_finite() {
                let [minx, miny, maxx, maxy] = self.bounds;
                self.bounds = [minx.min(x), miny.min(y), maxx.max(x), maxy.max(y)];
            }
        }
        self.children.push((rule, contours));
    }

    /// The pixels the mask spans: the outlines' bounds and a pixel around
    /// them - the empty border that a draw past the mask reads - cut to
    /// `within`, a rect `[x0, y0, x1, y1]`. An outline that misses it is
    /// left a single pixel there, which nothing covers.
    pub(crate) fn rect(&self, within: [i32; 4]) -> [i32; 4] {
        pixel_rect(self.bounds, within)
    }

    /// The key of this outline as a mask over `rect`, cut by `parent` - a
    /// mask's id and where `rect`'s corner lies in it.
    pub(crate) fn key(
        &self,
        rect: [i32; 4],
        parent: Option<(u64, [i32; 2])>,
        resolve_winding: bool,
        transposed: bool,
    ) -> MaskKey {
        let mut size = [(rect[2] - rect[0]) as u32, (rect[3] - rect[1]) as u32];
        if transposed {
            size.swap(0, 1);
        }
        MaskKey {
            size,
            parent,
            outline: self.words([rect[0], rect[1]], transposed).into(),
            intersections: Vec::new(),
            resolve_winding,
            transposed,
        }
    }

    fn words(&self, origin: [i32; 2], transposed: bool) -> Vec<i32> {
        let points: usize = self
            .children
            .iter()
            .flat_map(|(_, contours)| contours)
            .map(Vec::len)
            .sum();
        let mut outline = Vec::with_capacity(2 * points + 2 * self.children.len() + 8);
        for (rule, contours) in &self.children {
            outline.push(match rule {
                FillRule::NonZero => 0,
                FillRule::EvenOdd => 1,
            });
            outline.push(contours.len() as i32);
            for contour in contours {
                outline.push(contour.len() as i32);
                for &[x, y] in contour {
                    let mut point = [
                        subpixel(x - origin[0] as f32),
                        subpixel(y - origin[1] as f32),
                    ];
                    if transposed {
                        point.swap(0, 1);
                    }
                    outline.extend(point);
                }
            }
        }
        outline
    }
}

/// The pixels a mask over `bounds`, `[minx, miny, maxx, maxy]`, spans (see
/// [`MaskOutline::rect`]).
pub(crate) fn pixel_rect(bounds: [f32; 4], within: [i32; 4]) -> [i32; 4] {
    let [minx, miny, maxx, maxy] = bounds;
    // Past a range any target has, and what a float holds exactly.
    let pixel = |v: f32| v.clamp(-16_000_000.0, 16_000_000.0) as i32;
    let rect = [
        (pixel(minx.floor()) - 1).max(within[0]),
        (pixel(miny.floor()) - 1).max(within[1]),
        (pixel(maxx.ceil()) + 1).min(within[2]),
        (pixel(maxy.ceil()) + 1).min(within[3]),
    ];
    if rect[0] < rect[2] && rect[1] < rect[3] {
        rect
    } else {
        [within[0], within[1], within[0] + 1, within[1] + 1]
    }
}

fn subpixel(v: f32) -> i32 {
    // Far outside the mask the point only has to stay on its side of it.
    (v * SUBPIXELS).round().clamp(-1e9, 1e9) as i32
}

impl MaskKey {
    pub(super) fn device_clip_path(&self, origin: [i32; 2]) -> DeviceClipPath {
        DeviceClipPath {
            outline: self.outline.clone(),
            origin,
            size: self.size,
        }
    }

    pub(super) fn with_intersections(mut self, clips: &[MaskOutline], origin: [i32; 2]) -> Self {
        self.intersections = clips
            .iter()
            .map(|clip| clip.words(origin, self.transposed))
            .collect();
        self
    }

    /// Decode the geometry of this clip alone. Parent masks are retained
    /// separately in the clip stack and each participates in the intersection.
    pub(super) fn device_outline(&self, origin: [i32; 2]) -> Option<MaskOutline> {
        Self::decode_outline(&self.outline, origin)
    }

    fn decode_outline(mut words: &[i32], origin: [i32; 2]) -> Option<MaskOutline> {
        let mut outline = MaskOutline::default();
        while let [rule, count, rest @ ..] = words {
            words = rest;
            let rule = if *rule == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            let mut contours = Vec::new();
            for _ in 0..*count {
                let (count, rest) = words.split_first()?;
                let (coordinates, rest) =
                    rest.split_at_checked(usize::try_from(*count).ok()? * 2)?;
                words = rest;
                contours.push(
                    coordinates
                        .chunks_exact(2)
                        .map(|point| {
                            std::array::from_fn(|axis| {
                                origin[axis] as f32 + point[axis] as f32 / SUBPIXELS
                            })
                        })
                        .collect(),
                );
            }
            outline.child(rule, contours.into_iter());
        }
        words.is_empty().then_some(outline)
    }

    /// Recover the one contour of a convex mask. The key is already
    /// quantized on the same subpixel grid as its rasterization.
    pub(crate) fn convex_clip(&self, origin: [i32; 2]) -> Option<ConvexClip> {
        let [_, 1, count, coords @ ..] = self.outline.as_ref() else {
            return None;
        };
        let count = usize::try_from(*count).ok()?;
        if count < 3 || coords.len() != count * 2 {
            return None;
        }
        let mut points: Vec<_> = coords
            .chunks_exact(2)
            .map(|pair| [i64::from(pair[0]), i64::from(pair[1])])
            .collect();
        points.dedup();
        if points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return None;
        }

        // Uniform turns alone admit winding twice around a star. Limit
        // the direction changes along one axis to one full revolution.
        let edge = |a: [i64; 2], b: [i64; 2]| [b[0] - a[0], b[1] - a[1]];
        let mut before = edge(*points.last()?, points[0]);
        let (mut winding, mut first_x, mut previous_x, mut changes) = (0, 0, 0, 0);
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let after = edge(a, b);
            let turn = (before[0] * after[1] - before[1] * after[0]).signum();
            if turn != 0 {
                if winding != 0 && winding != turn {
                    return None;
                }
                winding = turn;
            } else if before[0] * after[0] + before[1] * after[1] < 0 {
                return None;
            }
            let x = after[0].signum();
            if x != 0 {
                if first_x == 0 {
                    first_x = x;
                } else if previous_x != x {
                    changes += 1;
                }
                previous_x = x;
            }
            before = after;
        }
        if winding == 0 || changes + usize::from(previous_x != first_x) != 2 {
            return None;
        }
        let points: Vec<_> = points
            .into_iter()
            .map(|[x, y]| {
                [
                    f64::from(origin[0]) + x as f64 / f64::from(SUBPIXELS),
                    f64::from(origin[1]) + y as f64 / f64::from(SUBPIXELS),
                ]
            })
            .collect();
        let bounds = Bounds::from_points(points.iter().map(|&[x, y]| (x as f32, y as f32)));
        Some(ConvexClip {
            points,
            bounds,
            winding: winding as f64,
        })
    }

    pub(crate) fn size(&self) -> [usize; 2] {
        [self.size[0] as usize, self.size[1] as usize]
    }

    /// Whether `other` has this key's outline and size: the same clip, cut
    /// by another mask or by none.
    pub(crate) fn same_outline(&self, other: &Self) -> bool {
        self.size == other.size
            && self.outline == other.outline
            && self.intersections == other.intersections
            && self.resolve_winding == other.resolve_winding
            && self.transposed == other.transposed
    }

    /// Rasterizes the outline the key was made of: each child's coverage
    /// under its rule, added up to the children's union.
    pub(crate) fn rasterize(&self, coverage: &mut Coverage) -> Vec<u8> {
        let [width, height] = self.size();
        let mut mask = vec![0; width * height];
        self.rasterize_onto(coverage, &mut mask);
        mask
    }

    /// Rasterizes the outline into `mask`, which it resizes to the key's.
    pub(crate) fn rasterize_into(&self, coverage: &mut Coverage, mask: &mut Vec<u8>) -> bool {
        let [width, height] = self.size();
        // Zeroed as a slice, which is a memset, and grown only past its length.
        mask.truncate(width * height);
        mask.fill(0);
        mask.resize(width * height, 0);
        self.rasterize_onto(coverage, mask)
    }

    /// Rasterize one shared filled region for the active path clips, in
    /// coordinates relative to the newest mask's origin.
    pub(crate) fn rasterize_intersection<'a>(
        &self,
        coverage: &mut Coverage,
        parents: impl Iterator<Item = (&'a MaskKey, [i32; 2])>,
    ) -> Option<Vec<u8>> {
        let mut outlines = vec![self.device_outline([0, 0])?];
        for (parent, origin) in parents {
            outlines.push(parent.device_outline(origin)?);
        }
        let size = self.size();
        let mut mask = vec![0; size[0] * size[1]];
        resolve_outlines(coverage, size, &outlines, false, &mut mask).then_some(mask)
    }

    fn rasterize_onto(&self, coverage: &mut Coverage, mask: &mut [u8]) -> bool {
        let [width, height] = self.size();
        if !self.intersections.is_empty() {
            let outlines = std::iter::once(self.outline.as_ref())
                .chain(self.intersections.iter().map(Vec::as_slice))
                .map(|words| Self::decode_outline(words, [0, 0]))
                .collect::<Option<Vec<_>>>();
            return outlines.is_some_and(|outlines| {
                resolve_outlines(coverage, [width, height], &outlines, self.transposed, mask)
            });
        }
        if self.resolve_winding
            && self.convex_clip([0, 0]).is_none()
            && let Some(outline) = self.device_outline([0, 0])
            && resolve_outlines(coverage, [width, height], &[outline], self.transposed, mask)
        {
            return true;
        }
        coverage.reset(width, height);
        let mut contour = std::mem::take(&mut coverage.points);
        let mut words = self.outline.iter().copied();
        while let (Some(rule), Some(contours)) = (words.next(), words.next()) {
            for _ in 0..contours {
                let points = words.next().unwrap_or(0);
                contour.clear();
                for _ in 0..points {
                    if let (Some(x), Some(y)) = (words.next(), words.next()) {
                        contour.push([x as f32 / SUBPIXELS, y as f32 / SUBPIXELS]);
                    }
                }
                coverage.contour(&contour);
            }
            let rule = if rule == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            coverage.resolve(rule, mask);
        }
        coverage.points = contour;
        true
    }
}

fn resolve_outlines(
    coverage: &mut Coverage,
    [width, height]: [usize; 2],
    outlines: &[MaskOutline],
    transposed: bool,
    mask: &mut [u8],
) -> bool {
    let bounds = Bounds {
        minx: 0.0,
        miny: 0.0,
        maxx: width as f32,
        maxy: height as f32,
    };
    let children = || {
        outlines.iter().enumerate().flat_map(|(group, outline)| {
            outline
                .children
                .iter()
                .map(move |(rule, contours)| (group, *rule, contours.as_slice()))
        })
    };
    coverage.reset(width, height);
    // Resolve the filled region before adding its area. In a pixel,
    // covered regions can overlap or have opposite winding.
    if intersection::sweep(children(), outlines.len(), bounds, |span| {
        coverage.contour(&span)
    })
    .is_none()
    {
        coverage.reset(width, height);
        // Sampling follows device rows even if the atlas stores the mask
        // transposed. Packing must not change the direction we integrate.
        return intersection::rasterize_sampled(
            children(),
            outlines.len(),
            [width, height],
            transposed,
            mask,
        )
        .is_some();
    }
    coverage.resolve(FillRule::NonZero, mask);
    true
}

/// A mask as an image, and the pixels it was uploaded from - what a mask
/// taken inside it is cut by.
#[derive(Debug)]
pub(crate) struct MaskImage {
    pub(crate) id: u64,
    pub(crate) image: ImageId,
    pub(crate) key: MaskKey,
    pub(crate) pixels: Vec<u8>,
    used: Cell<u64>,
}

impl MaskImage {
    pub(crate) fn size(&self) -> [usize; 2] {
        self.key.size()
    }

    /// What the mask holds: its pixels, and its image.
    fn bytes(&self) -> usize {
        bytes_of(self.size())
    }

    /// Cuts `pixels`, a mask of `size` whose corner lies at `offset` in
    /// this one, by this one's coverage.
    pub(crate) fn cut(&self, pixels: &mut [u8], size: [usize; 2], offset: [i32; 2]) {
        coverage::intersect(pixels, size, &self.pixels, self.size(), offset);
    }
}

/// The masks in use and in reach: found by key, counted against a budget,
/// and let go once two frames have gone by without a clip that took them -
/// a clip that moves leaves a mask a frame behind it. The images of masks
/// let go wait, a few of them, for a mask of their size to come.
#[derive(Debug)]
pub(crate) struct ClipMasks {
    masks: WordMap<MaskKey, Rc<MaskImage>>,
    asked: WordMap<Vec<u32>, Asked>,
    /// The request being asked, built where the last one was.
    pub(crate) request: Vec<u32>,
    bytes: usize,
    budget: usize,
    frame: u64,
    next_id: u64,
    spare: Vec<(ImageId, [usize; 2])>,
    // A command can still sample an image after its clip scope has closed.
    // The weak reference also tracks clips that stay active across submission.
    transient: Vec<(ImageId, Weak<MaskImage>)>,
    pub(crate) coverage: Coverage,
}

/// What a clip came to when it was asked for: its mask, and where the
/// mask's corner lies on the target.
#[derive(Debug)]
struct Asked {
    mask: Weak<MaskImage>,
    origin: [i32; 2],
    used: Cell<u64>,
}

/// How many frames a mask is kept after the last clip that took it.
const IDLE_FRAMES: u64 = 2;

/// How many images of masks let go are kept for the masks to come.
const SPARE_IMAGES: usize = 8;

/// A mask's image is this many pixels larger than the mask at most, each
/// way: its sides are rounded up to a multiple of it, so that a clip which
/// changes by a pixel from frame to frame finds an image of its size.
pub(crate) const IMAGE_GRANULARITY: usize = 64;

/// The size of the image a mask of `size` is kept in.
pub(crate) fn image_size(size: [usize; 2]) -> [usize; 2] {
    size.map(|side| side.max(1).div_ceil(IMAGE_GRANULARITY) * IMAGE_GRANULARITY)
}

/// The masks' default budget: sixteen megapixels of them - about eight
/// 1080p frames - each a byte a pixel as an image and another as the pixels
/// it was made from.
pub(crate) const DEFAULT_MASK_BUDGET: usize = 32 << 20;

/// What a mask of `size` holds: its pixels, and its image.
fn bytes_of(size: [usize; 2]) -> usize {
    let [width, height] = image_size(size);
    size[0] * size[1] + width * height
}

impl Default for ClipMasks {
    fn default() -> Self {
        Self {
            masks: WordMap::default(),
            asked: WordMap::default(),
            request: Vec::new(),
            bytes: 0,
            budget: DEFAULT_MASK_BUDGET,
            frame: 0,
            next_id: 1,
            spare: Vec::new(),
            transient: Vec::new(),
            coverage: Coverage::default(),
        }
    }
}

impl ClipMasks {
    pub(crate) fn budget(&self) -> usize {
        self.budget
    }

    /// What the masks and the spare images hold, in bytes.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Sets the budget, in bytes. Masks over it go once nothing draws
    /// under them; none at all clips every path on the stencil.
    pub(crate) fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    /// The mask of `key`, if it is kept, marked as used in this frame.
    pub(crate) fn get(&self, key: &MaskKey) -> Option<Rc<MaskImage>> {
        let mask = self.masks.get(key)?;
        mask.used.set(self.frame);
        Some(mask.clone())
    }

    /// The mask that `request` came to when a clip last asked with it, and
    /// where the mask's corner lies, if the mask is still kept; both are
    /// marked as used in this frame. A request is the clip bit for bit -
    /// its paths, the transform, the tolerances, the rect the mask may span
    /// and the mask around it - so the same request is the same mask, and
    /// no path has to be flattened to find it.
    pub(crate) fn asked(&self, request: &[u32]) -> Option<(Rc<MaskImage>, [i32; 2])> {
        let asked = self.asked.get(request)?;
        let mask = asked.mask.upgrade()?;
        asked.used.set(self.frame);
        mask.used.set(self.frame);
        Some((mask, asked.origin))
    }

    /// Remembers that `request` came to `mask`, its corner at `origin`.
    pub(crate) fn remember(&mut self, request: Vec<u32>, mask: &Rc<MaskImage>, origin: [i32; 2]) {
        let asked = Asked {
            mask: Rc::downgrade(mask),
            origin,
            used: Cell::new(self.frame),
        };
        self.asked.insert(request, asked);
    }

    /// Whether a mask of `size` fits the budget beside the masks this frame
    /// has used and those a clip still holds: spare images of other sizes
    /// make room for it first, then the other masks, least recently used
    /// first. The images let go for it come back, to be deleted; one of the
    /// mask's own size stays spare, for the mask.
    pub(crate) fn make_room(&mut self, size: [usize; 2]) -> (bool, Vec<ImageId>) {
        if bytes_of(size) > self.budget {
            return (false, Vec::new());
        }
        let fits = image_size(size);
        let image_bytes = fits[0] * fits[1];
        // What the mask adds: its pixels, and its image unless a spare one serves.
        let needs = |spare: &[(ImageId, [usize; 2])]| {
            let served = spare.iter().any(|(_, size)| *size == fits);
            size[0] * size[1] + if served { 0 } else { image_bytes }
        };
        let mut dropped = Vec::new();
        let mut at = 0;
        while self.bytes + needs(&self.spare) > self.budget && at < self.spare.len() {
            if self.spare[at].1 == fits {
                at += 1;
            } else {
                let (image, spare) = self.spare.swap_remove(at);
                self.bytes -= spare[0] * spare[1];
                dropped.push(image);
            }
        }
        if self.bytes + needs(&self.spare) > self.budget {
            let mut idle: Vec<(u64, MaskKey)> = self
                .masks
                .iter()
                .filter(|(_, mask)| mask.used.get() < self.frame && Rc::strong_count(mask) == 1)
                .map(|(key, mask)| (mask.used.get(), key.clone()))
                .collect();
            idle.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in idle {
                if self.bytes + needs(&self.spare) <= self.budget {
                    break;
                }
                let Some(mask) = self.masks.remove(&key) else {
                    continue;
                };
                self.bytes -= mask.bytes();
                let served = self.spare.iter().any(|(_, size)| *size == fits);
                if image_size(mask.size()) == fits && !served {
                    self.bytes += image_bytes;
                    self.spare.push((mask.image, fits));
                } else {
                    dropped.push(mask.image);
                }
            }
        }
        // Evictions need releasing even when the new mask still does not fit.
        (self.bytes + needs(&self.spare) <= self.budget, dropped)
    }

    /// An image let go by another mask that one of `size` fits exactly.
    pub(crate) fn spare_image(&mut self, size: [usize; 2]) -> Option<ImageId> {
        let fits = image_size(size);
        let at = self.spare.iter().position(|(_, spare)| *spare == fits)?;
        let (image, spare) = self.spare.swap_remove(at);
        self.bytes -= spare[0] * spare[1];
        Some(image)
    }

    /// Keeps a mask in the retained cache or for submission only.
    pub(crate) fn keep(
        &mut self,
        key: MaskKey,
        image: ImageId,
        pixels: Vec<u8>,
        cached: bool,
    ) -> Rc<MaskImage> {
        let mask = Rc::new(MaskImage {
            id: self.next_id,
            image,
            key,
            pixels,
            used: Cell::new(self.frame),
        });
        self.next_id += 1;
        if cached {
            self.bytes += mask.bytes();
            self.masks.insert(mask.key.clone(), mask.clone());
        } else {
            self.transient.push((image, Rc::downgrade(&mask)));
        }
        mask
    }

    /// A frame has been flushed: the masks it drew under are no longer held
    /// by it, and those no clip has taken for two frames are let go. Their
    /// images are spare, but for the ones that come back, to be deleted.
    pub(crate) fn end_frame(&mut self) -> Vec<ImageId> {
        self.frame += 1;
        let frame = self.frame;
        let mut dropped = Vec::new();
        self.transient.retain(|(image, mask)| {
            let active = mask.strong_count() > 0;
            if !active {
                dropped.push(*image);
            }
            active
        });
        let (spare, bytes) = (&mut self.spare, &mut self.bytes);
        // What was spare for a frame found no mask of its size.
        for (image, size) in spare.drain(..) {
            *bytes -= size[0] * size[1];
            dropped.push(image);
        }
        self.masks.retain(|_, mask| {
            let keep = mask.used.get() + IDLE_FRAMES > frame || Rc::strong_count(mask) > 1;
            if !keep {
                *bytes -= mask.bytes();
                let size = image_size(mask.size());
                if spare.len() < SPARE_IMAGES {
                    *bytes += size[0] * size[1];
                    spare.push((mask.image, size));
                } else {
                    dropped.push(mask.image);
                }
            }
            keep
        });
        // A request goes with its mask, or after as long unasked: a clip
        // that moves asks anew every frame.
        self.asked.retain(|_, asked| {
            asked.used.get() + IDLE_FRAMES > frame && asked.mask.strong_count() > 0
        });
        dropped
    }
}
