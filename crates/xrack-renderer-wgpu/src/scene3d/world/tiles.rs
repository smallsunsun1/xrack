//! Bounded nonblocking page I/O. Tile files contain tightly packed RGBA8
//! sRGB texels. Reading the root is an explicit setup cost.
use super::{Tile, VirtualTexture};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::{Path, PathBuf},
};
use xrack_assets::{AssetPool, Preload};
use xrack_runtime::SceneScope;

pub struct TileDirectory {
    root: PathBuf,
    bytes: usize,
    pool: AssetPool<Tile, Vec<u8>>,
    failures: BTreeMap<Tile, String>,
    scope: SceneScope,
}
fn payload(root: &Path, tile: Tile, length: usize) -> io::Result<Vec<u8>> {
    let path = root
        .join(format!("{}-{}-{}.rgba", tile.mip, tile.x, tile.y))
        .canonicalize()?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid virtual tile path",
        ));
    }
    let mut data = Vec::with_capacity(length);
    std::fs::File::open(path)?
        .take(length as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() != length {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wrong virtual tile size",
        ));
    }
    Ok(data)
}
impl TileDirectory {
    /// Use tile name mip-x-y.rgba. Mip 0 is the most detailed level.
    pub fn open(
        dir: &Path,
        edge: u32,
        side: u32,
        slots: u32,
        uploads_per_frame: u32,
    ) -> io::Result<(VirtualTexture, Self)> {
        if !side.is_power_of_two()
            || side > 128
            || !(1..=1024).contains(&edge)
            || !(2..=256).contains(&slots)
            || !(1..=8).contains(&uploads_per_frame)
            || uploads_per_frame >= slots
            || u64::from(edge).pow(2) * u64::from(slots) * 4 > 256 * 1024 * 1024
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid atlas layout",
            ));
        }
        let root = dir.canonicalize()?;
        let bytes = 4 * edge as usize * edge as usize;
        let tile = payload(
            &root,
            Tile {
                mip: side.ilog2(),
                x: 0,
                y: 0,
            },
            bytes,
        )?;
        let pool = AssetPool::new(
            2 * uploads_per_frame as usize * bytes,
            uploads_per_frame as usize,
        );
        Ok((
            VirtualTexture {
                edge,
                side,
                slots,
                uploads_per_frame,
                root: tile,
            },
            Self {
                root,
                bytes,
                pool,
                failures: BTreeMap::new(),
                scope: SceneScope::new(),
            },
        ))
    }
    /// Call only from the registered world loader. Dropping the source
    /// invalidates its outstanding Tokio jobs.
    pub fn request(&mut self, key: Tile) -> Result<Option<Vec<u8>>, String> {
        self.failures.extend(self.pool.poll());
        if let Some(e) = self.failures.remove(&key) {
            return Err(e);
        }
        let root = self.root.clone();
        let bytes = self.bytes;
        match self
            .pool
            .preload(key, bytes, self.scope.token(), move |_| {
                payload(&root, key, bytes).map_err(|e| format!("{key:?}: {e}"))
            })? {
            Preload::Ready(data) => Ok(Some((*data).clone())),
            Preload::Pending => Ok(None),
        }
    }
}
