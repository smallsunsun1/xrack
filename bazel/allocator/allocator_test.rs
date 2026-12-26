//! Check the actual heap behind standard allocation APIs.
use std::alloc::{Layout, alloc_zeroed, dealloc, realloc};
#[cfg(xrack_windows_allocator)]
use xrack_windows_allocator as _;

unsafe extern "C" {
    fn xrack_native_allocations_use_mimalloc() -> bool;
    fn mi_is_in_heap_region(ptr: *const u8) -> bool;
}

#[test]
fn rust_and_native_allocations_use_the_same_heap() {
    let bytes = std::hint::black_box(vec![0u8; 509]);
    // SAFETY: probe only live pointers and free each through its original API.
    unsafe {
        assert!(mi_is_in_heap_region(bytes.as_ptr()), "Rust Vec");
        let layout = Layout::from_size_align(1024, 128).unwrap();
        let ptr = alloc_zeroed(layout);
        assert!(!ptr.is_null());
        assert!(mi_is_in_heap_region(ptr), "aligned allocation");
        assert_eq!(ptr.align_offset(layout.align()), 0);
        assert!(
            std::slice::from_raw_parts(ptr, layout.size())
                .iter()
                .all(|&x| x == 0)
        );
        ptr.write(42);
        let grown = Layout::from_size_align(8192, layout.align()).unwrap();
        let resized = realloc(ptr, layout, grown.size());
        assert!(!resized.is_null());
        assert!(mi_is_in_heap_region(resized), "resized allocation");
        assert_eq!(resized.align_offset(grown.align()), 0);
        assert_eq!(resized.read(), 42);
        dealloc(resized, grown);
        assert!(xrack_native_allocations_use_mimalloc(), "malloc / new");
    }
}
