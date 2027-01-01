//! Snapshot each revision of a reactive texture only once.
use super::{MeshImage, TextureData2D, TextureData3D, VolumeImage3D};
use crate::VecModel;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, Weak},
};

type SnapshotCache<const D: usize, T> = RefCell<VecDeque<(((u64, u64), [u32; D]), Weak<T>)>>;

fn snapshot<const D: usize, T: 'static>(
    cache: &'static std::thread::LocalKey<SnapshotCache<D, T>>,
    size: [u32; D],
    count: usize,
    pixels: &VecModel<i64>,
    image: impl FnOnce(&VecModel<i64>) -> Option<T>,
) -> Option<Arc<T>> {
    if pixels.len() != count {
        return None;
    }
    let key = (pixels.contents_stamp(), size);
    if let Some(cached) = cache.with_borrow(|textures| {
        textures
            .iter()
            .find(|(id, _)| *id == key)
            .and_then(|(_, image)| image.upgrade())
    }) {
        return Some(cached);
    }
    let image = Arc::new(image(pixels)?);
    cache.with_borrow_mut(|textures| {
        textures.retain(|(id, value)| *id != key && value.strong_count() != 0);
        textures.truncate(31);
        textures.push_front((key, Arc::downgrade(&image)));
    });
    Some(image)
}

fn copy_model_bytes(pixels: &VecModel<i64>, count: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).ok()?;
    pixels.visit_rows_untracked(count, |_, _, value| {
        if let Ok(byte) = u8::try_from(*value) {
            bytes.push(byte);
        }
    });
    (bytes.len() == count).then_some(bytes)
}

thread_local! {
    static TEXTURES: SnapshotCache<2, MeshImage> =
        const { RefCell::new(VecDeque::new()) };
    static VOLUMES: SnapshotCache<3, VolumeImage3D> =
        const { RefCell::new(VecDeque::new()) };
}

impl TextureData2D {
    pub fn from_model(width: i64, height: i64, pixels: &VecModel<i64>) -> Self {
        let Some(size) = Self::dimensions(width, height) else {
            return Self::default();
        };
        let count = Self::byte_len(size);
        Self(
            snapshot(&TEXTURES, size, count, pixels, |pixels| {
                let bytes = match pixels.packed_bytes() {
                    Some(bytes) => bytes?,
                    None => Arc::new(copy_model_bytes(pixels, count)?),
                };
                Some(MeshImage::from_shared_rgba(size, bytes))
            }),
            None,
        )
    }

    /// Share packed row-major RGBA bytes with an editable model. A write
    /// detaches the model's bytes if an immutable texture still owns them.
    pub fn rgba_bytes(&self) -> crate::VecModel<i64> {
        self.0
            .as_ref()
            .and_then(|image| image.shared_rgba())
            .map_or_else(crate::VecModel::default, crate::VecModel::from_packed_bytes)
    }
}

impl TextureData3D {
    pub fn from_model(width: i64, height: i64, depth: i64, voxels: &VecModel<i64>) -> Self {
        let Some((size, count)) = Self::dimensions(width, height, depth) else {
            return Self::default();
        };
        Self(snapshot(&VOLUMES, size, count, voxels, |voxels| {
            VolumeImage3D::new(size, count, copy_model_bytes(voxels, count)?)
        }))
    }
}
