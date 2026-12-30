//! Cache immutable pipeline and sampler state by exact descriptors on one device.
//! Only immutable driver objects are shared. A descriptor pool, command
//! allocator or completion fence belongs to exactly one running dispatch.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};

type Cell<V> = Arc<OnceLock<Result<V, String>>>;
type Entries<K, V> = VecDeque<(u32, Arc<K>, Cell<V>)>;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) type Samplers<T> = Pipelines<[wgpu::SamplerDescriptor<'static>], Arc<T>>;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
impl<T> Samplers<T> {
    pub fn prepare(
        &self,
        desc: &[wgpu::SamplerDescriptor<'static>],
        create: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        self.acquire_object("native_sampler", desc, desc.len() as u32, || {
            create().map(Arc::new)
        })
    }
}
pub(super) struct Pipelines<K: ?Sized, V>(Arc<Mutex<Entries<K, V>>>);
impl<K: ?Sized, V> Clone for Pipelines<K, V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<K: ?Sized, V> Default for Pipelines<K, V> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(VecDeque::new())))
    }
}
impl<K: ?Sized + PartialEq, V: Clone> Pipelines<K, V>
where
    for<'a> Arc<K>: From<&'a K>,
{
    #[cfg(any(
        test,
        all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )
    ))]
    pub fn acquire(
        &self,
        text: &K,
        bindings: u32,
        create: impl FnOnce() -> Result<V, String>,
    ) -> Result<V, String> {
        self.acquire_object("native_pipeline", text, bindings, create)
    }
    pub fn acquire_object(
        &self,
        kind: &'static str,
        text: &K,
        bindings: u32,
        create: impl FnOnce() -> Result<V, String>,
    ) -> Result<V, String> {
        let bytes = std::mem::size_of_val(text);
        if bytes
            > if kind == "shader_ir" {
                96 * 1024
            } else {
                512 * 1024
            }
        {
            return create();
        }
        let (slot, hit) = {
            let mut table = self.0.lock().map_err(|_| "pipeline cache poisoned")?;
            let found = table
                .iter()
                .position(|(n, k, _)| *n == bindings && k.as_ref() == text);
            let entry = found
                .and_then(|i| table.remove(i))
                .unwrap_or_else(|| (bindings, Arc::from(text), Arc::new(OnceLock::new())));
            let slot = entry.2.clone();
            table.truncate(31);
            table.push_front(entry);
            (slot, found.is_some())
        };
        let result = slot.get_or_init(create).clone();
        if result.is_err()
            && let Ok(mut table) = self.0.lock()
        {
            table.retain(|(_, _, v)| !Arc::ptr_eq(v, &slot))
        }
        super::event(
            || serde_json::json!({"type":kind,"hit":hit,"bytes":bytes,"bindings":bindings,"ready":result.is_ok()}),
        );
        result
    }
}

#[test]
fn rdg_native_pipeline_cache_reuses_only_matching_successes() -> Result<(), String> {
    let cache = Pipelines::<str, usize>::default();
    assert!(cache.acquire("main", 1, || Err("compile".into())).is_err());
    assert_eq!(cache.acquire("main", 1, || Ok(1))?, 1);
    assert_eq!(cache.clone().acquire("main", 1, || Ok(2))?, 1);
    assert_eq!(cache.acquire("main", 2, || Ok(2))?, 2);
    assert_eq!(cache.acquire("variant", 1, || Ok(3))?, 3);
    for i in 0..33 {
        cache.acquire(&i.to_string(), 1, || Ok(4))?;
    }
    assert_eq!(cache.acquire("main", 1, || Ok(5))?, 5);
    Ok(())
}
