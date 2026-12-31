//! Rust uses the Windows process heap by default. The native CRT redirects
//! alone therefore cannot cover Rust allocations in the Bazel desktop tools.
#![no_std]

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;

/// The CRT override imports the architecture-specific redirection DLL.
/// A desktop host that republishes itself must carry both files.
pub const PLAYER_LIBRARIES: &[&str] = &[
    "mimalloc-override.dll",
    if cfg!(target_arch = "aarch64") {
        "mimalloc-redirect-arm64.dll"
    } else {
        "mimalloc-redirect.dll"
    },
];
pub const PLAYER_NOTICE: (&str, &[u8]) = ("mimalloc.txt", include_bytes!("LICENSE-mimalloc"));

// These symbols come from the same @mimalloc target as the native overrides.
unsafe extern "C" {
    fn mi_malloc_aligned(size: usize, alignment: usize) -> *mut c_void;
    fn mi_zalloc_aligned(size: usize, alignment: usize) -> *mut c_void;
    fn mi_realloc_aligned(ptr: *mut c_void, size: usize, alignment: usize) -> *mut c_void;
    fn mi_free(ptr: *mut c_void);
}

struct ToolHeap;

#[global_allocator]
static ALLOCATOR: ToolHeap = ToolHeap;

// SAFETY: mimalloc supports concurrent callers and the power-of-two alignments
// guaranteed by Layout. Null propagates to Rust's allocation error handling.
unsafe impl GlobalAlloc for ToolHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller supplies a nonzero size and a valid alignment.
        unsafe { mi_malloc_aligned(layout.size(), layout.align()).cast() }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same layout contract as alloc, with zero initialization.
        unsafe { mi_zalloc_aligned(layout.size(), layout.align()).cast() }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: ptr belongs to this allocator. A failed resize leaves it live.
        unsafe { mi_realloc_aligned(ptr.cast(), new_size, layout.align()).cast() }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _: Layout) {
        // SAFETY: mi_free accepts every aligned allocation above exactly once.
        unsafe { mi_free(ptr.cast()) }
    }
}
