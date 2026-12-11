use std::{collections::VecDeque, rc::Rc};
use web_time::Instant;
use xrack_runtime::LoadedImage;

use super::LoadKey;

use xrack_runtime::ImageAsset;

const BYTE_BUDGET: usize = 16 * 1024 * 1024;

struct Entry {
    key: Rc<LoadKey>,
    image: LoadedImage,
    expires: Instant,
    bytes: usize,
}

// Only HTTP responses with an explicit freshness lifetime are retained after
// their last view is removed. The renderer's memory-pressure path drops these
// references without removing images currently owned by the application.
#[derive(Default)]
pub(super) struct FreshCache {
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl FreshCache {
    pub(super) fn get(&mut self, key: &LoadKey, now: Instant) -> Option<LoadedImage> {
        self.prune(now);
        let index = self.entries.iter().position(|entry| *entry.key == *key)?;
        let entry = self.entries.remove(index)?;
        let image = entry.image.clone();
        self.entries.push_back(entry);
        Some(image)
    }

    pub(super) fn insert(
        &mut self,
        key: Rc<LoadKey>,
        image: LoadedImage,
        expires: Instant,
        now: Instant,
    ) {
        let asset = ImageAsset::Loaded(image.clone());
        let bytes = asset.pixels().map_or(0, |pixels| pixels.bytes.len());
        let decoded_bytes = image
            .canvas_pixels()
            .map_or(0, |pixels| pixels.rgba().len());
        let bytes = bytes.saturating_add(decoded_bytes);
        if expires <= now || bytes > BYTE_BUDGET {
            return;
        }
        self.prune(now);
        while self.bytes + bytes > BYTE_BUDGET || self.entries.len() >= super::CACHED_IMAGES {
            let Some(entry) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= entry.bytes;
        }
        self.entries.push_back(Entry {
            key,
            image,
            expires,
            bytes,
        });
        self.bytes += bytes;
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    fn prune(&mut self, now: Instant) {
        self.entries.retain(|entry| {
            let still_fresh = now < entry.expires;
            if !still_fresh {
                self.bytes -= entry.bytes;
            }
            still_fresh
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use xrack_runtime::ImageFormat;

    fn key(i: u8) -> Rc<LoadKey> {
        Rc::new(LoadKey {
            url: format!("https://example.org/{i}.png").into(),
            size: [1024, 1024],
            provider_generation: None,
        })
    }

    #[test]
    fn expired_and_trimmed_entries_release_their_images() {
        let mut cache = FreshCache::default();
        let now = Instant::now();
        let expires = now + Duration::from_secs(1);
        let image = LoadedImage::new(ImageFormat::Svg, vec![0; 16], [1, 1]);
        let weak = image.downgrade();
        cache.insert(key(0), image, expires, now);
        assert!(cache.get(&key(0), now).is_some());
        assert!(cache.get(&key(0), expires).is_none());
        assert!(weak.upgrade().is_none());
        assert_eq!(cache.bytes, 0);

        let image = LoadedImage::new(ImageFormat::Svg, vec![0; 16], [1, 1]);
        let weak = image.downgrade();
        cache.insert(key(1), image, expires, now);
        cache.clear();
        assert!(weak.upgrade().is_none());
        assert_eq!(cache.bytes, 0);
    }

    #[test]
    fn retains_recent_entries_within_the_byte_budget() {
        let mut cache = FreshCache::default();
        let now = Instant::now();
        let expiry = now + Duration::from_secs(60);
        let image = || LoadedImage::new(ImageFormat::Rgba8, vec![0; BYTE_BUDGET / 4], [1024, 1024]);
        for index in 0..4 {
            cache.insert(key(index), image(), expiry, now);
        }
        assert!(cache.get(&key(0), now).is_some());
        cache.insert(key(4), image(), expiry, now);
        assert_eq!(cache.bytes, BYTE_BUDGET);
        assert!(cache.get(&key(1), now).is_none());
        assert!(cache.get(&key(0), now).is_some());
        assert!(cache.get(&key(4), now).is_some());
    }
}
