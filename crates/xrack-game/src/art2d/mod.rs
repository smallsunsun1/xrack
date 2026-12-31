//! Shared 2D artwork, animation and world geometry. Pixel payloads are kept
//! outside serialized level and rig documents.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod book;
mod channels;
pub use channels::SurfaceMaps;
mod constraints;
mod contacts;
mod controller;
mod fracture;
mod geometry;
mod light_asset;
mod lighting;
mod map;
mod motion;
mod objects;
mod order;
mod pack;
mod page;
mod pager;
mod platform;
mod regions;
mod remesh;
mod retarget;
pub use regions::*;
pub use retarget::*;
mod rig;
mod rules;
mod shadows;
use shadows::validate_silhouette;
mod skeleton;
mod stream;
mod terrain;
#[cfg(test)]
mod tests;

pub use book::*;
pub use constraints::*;
pub use contacts::*;
pub use controller::*;
pub use fracture::*;
pub use geometry::{
    Contour, Control, Mesh, Path, Stroke, collider, contours, intersections, triangulate,
};
pub use lighting::*;
pub use map::*;
pub use motion::*;
pub use objects::*;
pub use order::{
    Blend, Camera, Clip, Draw, Focus, Material, ShadowSource, SortAxis, SortKey, View,
    WaterSurface, order,
};
pub use pack::{
    Atlas, AtlasPage, AtlasSettings, Attachment, Costume, Frame, FrameKey, Library, Slot,
    SpriteInput, Wardrobe,
};
pub use page::*;
pub use pager::*;
pub use platform::*;
pub use rig::{ChainSpring, Deformed, Influences, Joint, Morph, Pose, Skin, Spring};
pub use rules::*;
pub use stream::*;
pub use terrain::{Decoration, Strip};
pub type Point = [f32; 2];
pub type Color = [u8; 4];
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: Point,
    pub y: Point,
    pub offset: Point,
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            x: [1., 0.],
            y: [0., 1.],
            offset: [0.; 2],
        }
    }
}
impl Transform {
    /// Radians in the logical XY plane.
    pub fn trs(position: Point, angle: f32, scale: Point) -> Self {
        let (s, c) = crate::math2d::sin_cos(angle);
        Self {
            x: [c * scale[0], s * scale[0]],
            y: [-s * scale[1], c * scale[1]],
            offset: position,
        }
    }
    pub fn vector(self, p: Point) -> Point {
        add(mul(self.x, p[0]), mul(self.y, p[1]))
    }
    pub fn map(self, p: Point) -> Point {
        add(self.vector(p), self.offset)
    }
    pub fn then(self, b: Self) -> Self {
        Self {
            x: b.vector(self.x),
            y: b.vector(self.y),
            offset: b.map(self.offset),
        }
    }
    pub fn inverse(self) -> Option<Self> {
        let d = cross(self.x, self.y);
        if !(d.abs() > 1e-8 && d.is_finite()) {
            return None;
        }
        let mut result = Self {
            x: [self.y[1] / d, -self.x[1] / d],
            y: [-self.y[0] / d, self.x[0] / d],
            offset: [0.; 2],
        };
        result.offset = mul(result.vector(self.offset), -1.);
        Some(result)
    }
    pub fn valid(self) -> bool {
        [self.x, self.y, self.offset].into_iter().all(valid)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Image {
    size: [u32; 2],
    rgba: Vec<u8>,
}
impl Image {
    pub const MAX_PIXELS: usize = 16_777_216;
    pub fn new(size: [u32; 2], rgba: Vec<u8>) -> Result<Self> {
        require(
            rgba.len() == Self::byte_count(size)?,
            "RGBA dimensions do not match pixels",
        )?;
        Ok(Self { size, rgba })
    }
    pub fn blank(size: [u32; 2]) -> Result<Self> {
        Self::new(size, vec![0; Self::byte_count(size)?])
    }
    pub fn byte_count([w, h]: [u32; 2]) -> Result<usize> {
        let n = u64::from(w) * u64::from(h);
        require(
            w.max(h) <= 16384 && n > 0 && n <= Self::MAX_PIXELS as u64,
            "Image must contain 1 to 16M pixels and fit a 16k edge",
        )?;
        Ok(n as usize * 4)
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn pixels(&self) -> &[u8] {
        &self.rgba
    }
    pub fn into_pixels(self) -> Vec<u8> {
        self.rgba
    }
    pub fn get(&self, [x, y]: [u32; 2]) -> Color {
        if x >= self.size[0] || y >= self.size[1] {
            return [0; 4];
        }
        self.rgba.as_chunks::<4>().0[(x + self.size[0] * y) as usize]
    }
    pub fn put(&mut self, [x, y]: [u32; 2], c: Color) {
        if x < self.size[0] && y < self.size[1] {
            self.rgba.as_chunks_mut::<4>().0[(x + self.size[0] * y) as usize] = c;
        }
    }
}
fn valid(p: Point) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() < 1e8)
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Point, s: f32) -> Point {
    [a[0] * s, a[1] * s]
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: Point, b: Point) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}
fn len(a: Point) -> f32 {
    crate::math2d::length(a)
}
fn norm(p: Point) -> Point {
    mul(p, 1. / len(p).max(1e-8))
}
fn perp(p: Point) -> Point {
    [-p[1], p[0]]
}
fn lerp(a: Point, b: Point, t: f32) -> Point {
    add(a, mul(sub(b, a), t))
}
fn require(test: bool, msg: &str) -> Result<()> {
    if test { Ok(()) } else { Err(msg.to_string()) }
}
