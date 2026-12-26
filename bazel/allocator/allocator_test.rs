//! Check the actual heap behind standard allocation APIs.
use std::alloc::{GlobalAlloc, Layout, System};

unsafe extern "C" {
    fn xrack_native_allocations_use_mimalloc() -> bool;
    fn mi_is_in_heap_region(ptr: *const u8) -> bool;
}

#[test]
fn rust_system_and_native_allocations_use_the_same_heap() {
    let bytes = std::hint::black_box(vec![0u8; 509]);
    // SAFETY: probe only live pointers and free each through its original API.
    unsafe {
        assert!(mi_is_in_heap_region(bytes.as_ptr()), "Rust Vec");
        let layout = Layout::from_size_align(1024, 128).unwrap();
        let ptr = System.alloc_zeroed(layout);
        assert!(!ptr.is_null());
        let managed = mi_is_in_heap_region(ptr);
        System.dealloc(ptr, layout);
        assert!(managed, "aligned System allocation");
        assert!(xrack_native_allocations_use_mimalloc(), "malloc / new");
    }
}
