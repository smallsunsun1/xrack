//! Optional lookahead for SVG animations with a known list of logical sizes.
//! The active scene owns the hint and its worker leases. A miss always draws
//! synchronously at the exact requested size, including on a DPI change.
use crate::{AssetPool, MAX_ASSET_BYTES, MAX_IMAGE_DIMENSION, Raster, rasterize_svg};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};
use xrack_runtime::{Image, ImageAsset, ImageFormat, ImageIdentity, SceneScope, SceneToken};

const BUDGET: usize = 16 * 1024 * 1024;
const LOOKAHEAD: usize = 4;

struct Animation {
    id: ImageIdentity,
    owner: SceneToken,
    bytes: Arc<[u8]>,
    frames: Vec<[f32; 2]>,
    rasters: RefCell<AssetPool<[u32; 2], Raster>>,
}

thread_local! {
    // The scope is the only strong owner. Asset identities never alias a
    // different byte sequence, even when loaded from a runtime image.
    static ACTIVE: RefCell<Vec<Weak<Animation>>> = const { RefCell::new(Vec::new()) };
}

/// Supply sizes in playback order. No work is queued until the renderer
/// observes a matching size, at which point the device scale is known.
pub fn register_svg_sequence(scope: &mut SceneScope, image: Image, frames: Vec<[f32; 2]>) -> bool {
    let asset = ImageAsset::from(image);
    let Some(source) = asset.pixels() else {
        return false;
    };
    if source.format != ImageFormat::Svg
        || source.edges.is_some()
        || source.bytes.len() as u64 > MAX_ASSET_BYTES
        || !(2..=256).contains(&frames.len())
        || frames.iter().flatten().any(|&n| !n.is_finite() || n <= 0.)
    {
        return false;
    }
    let animation = Rc::new(Animation {
        id: source.identity,
        owner: scope.token(),
        bytes: Arc::from(source.bytes),
        frames,
        rasters: RefCell::new(AssetPool::new(BUDGET, 1)),
    });
    ACTIVE.with_borrow_mut(|entries| {
        entries.retain(|entry| entry.strong_count() != 0);
        entries.push(Rc::downgrade(&animation));
    });
    scope.retain(animation);
    true
}

/// A registered animated mask also predicts which GPU pipelines the UI
/// will need. The job factory runs on the caller, before the first pulse.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn prepare_svg_draws<F: FnOnce() + Send + 'static>(make: impl FnOnce() -> Option<F>) {
    let active = ACTIVE.with_borrow(|entries| {
        entries
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|a| a.owner.is_alive())
    });
    if let Some(animation) = active
        && let Some(job) = make()
    {
        let owner = animation.owner.clone();
        // Failure leaves normal on-demand rendering available.
        let _ = animation.rasters.borrow().launch(move || {
            if owner.is_alive() {
                job();
            }
        });
    }
}

impl Animation {
    fn fetch(&self, size: [u32; 2], scale: f32) -> Option<Rc<Raster>> {
        let mut pool = self.rasters.borrow_mut();
        let _ = pool.poll();
        let ready = pool.get(&size);
        static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE.get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1")) {
            eprintln!(
                "svg width={} height={} prepared={}",
                size[0],
                size[1],
                u8::from(ready.is_some())
            );
        }
        if !pool.worker_available() {
            return ready;
        }
        let pixels = |frame: &[f32; 2]| frame.map(|n| (n * scale).ceil() as u32);
        let Some(index) = self.frames.iter().position(|f| pixels(f) == size) else {
            return ready;
        };
        let mut jobs: Vec<([u32; 2], usize, SceneToken)> = Vec::new();
        // Count *all* forthcoming frames, including hits, against the
        // lookahead. Skipping hot frames here would evict them to make room
        // for distant sizes, just before the renderer requested them.
        let mut held = Vec::new();
        let mut remaining = BUDGET.saturating_sub(pool.usage().pinned_bytes);
        for key in self.frames[index + 1..].iter().take(LOOKAHEAD).map(pixels) {
            if key == size || jobs.iter().any(|&(other, _, _)| other == key) {
                continue;
            }
            if !key.iter().all(|n| (1..=MAX_IMAGE_DIMENSION).contains(n)) {
                break;
            }
            let bytes = key[0] as usize * key[1] as usize * 4;
            if bytes > remaining {
                break;
            }
            remaining -= bytes;
            if let Some(hit) = pool.get(&key) {
                held.push(hit);
            } else {
                jobs.push((key, bytes, self.owner.clone()));
            }
        }
        if !jobs.is_empty() {
            let bytes = self.bytes.clone();
            let _ = pool.preload_group(&jobs, move |size, _| rasterize_svg(&bytes, size));
        }
        ready
    }
}

/// Full-image requests only. The render thread never waits on an asset job.
#[doc(hidden)]
pub fn prepared_svg(id: ImageIdentity, size: [u32; 2], scale: f32) -> Option<Rc<Raster>> {
    if cfg!(target_family = "wasm") || !scale.is_finite() || scale <= 0. {
        return None;
    }
    ACTIVE.with_borrow(|entries| {
        entries
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|animation| animation.id == id && animation.owner.is_alive())
            .and_then(|animation| animation.fetch(size, scale))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><circle cx="5" cy="5" r="4" fill="red"/></svg>"#;

    fn image() -> Image {
        Image::Embedded {
            format: ImageFormat::Svg,
            bytes: SVG,
            size: [10, 10],
        }
    }

    #[test]
    fn cached_neighbours_do_not_expand_the_lookahead() {
        let mut scope = SceneScope::new();
        assert!(register_svg_sequence(
            &mut scope,
            image(),
            (1..=10).map(|n| [n as f32; 2]).collect()
        ));
        let animation = ACTIVE.with_borrow(|a| a.last().unwrap().upgrade().unwrap());
        for n in 2..=5 {
            let frame = rasterize_svg(SVG, [n, n]).unwrap();
            animation
                .rasters
                .borrow_mut()
                .insert([n, n], frame.rgba.len(), frame)
                .unwrap();
        }
        assert!(animation.fetch([1, 1], 1.).is_none());
        assert_eq!(animation.rasters.borrow().usage().loading_bytes, 0);
    }

    #[test]
    fn preparation_is_exact_and_owned_by_the_scene() {
        let mut scope = SceneScope::new();
        let id = ImageAsset::from(image()).pixels().unwrap().identity;
        assert!(!register_svg_sequence(
            &mut scope,
            image(),
            vec![[f32::NAN, 1.]; 2]
        ));
        assert!(register_svg_sequence(
            &mut scope,
            image(),
            vec![[4., 4.], [5.25, 4.25], [5.25, 4.25]]
        ));
        assert!(prepared_svg(id, [8, 8], 2.).is_none());
        let start = std::time::Instant::now();
        let raster = loop {
            if let Some(raster) = prepared_svg(id, [11, 9], 2.) {
                break raster;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert_eq!(raster.size, [11, 9]);
        assert_eq!(raster.rgba, rasterize_svg(SVG, [11, 9]).unwrap().rgba);
        assert!(prepared_svg(id, [12, 9], 2.).is_none());
        assert!(prepared_svg(ImageIdentity::Loaded(u64::MAX), [11, 9], 2.).is_none());
        scope.clear();
        assert!(prepared_svg(id, [11, 9], 2.).is_none());
    }
}
