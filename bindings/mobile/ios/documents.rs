use crate::c::{Bytes, array, ffi};
use std::{ffi::c_void, ptr};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_ios_copy_opened_documents(
    urls: *const *const c_void,
    count: usize,
    max_total_bytes: u64,
) -> *mut xrack_platform_winit::OpenedDocuments {
    ffi(ptr::null_mut(), || {
        let urls = unsafe { array(urls, count)? };
        let batch =
            unsafe { xrack_platform_winit::copy_ios_opened_documents(urls, max_total_bytes)? };
        Ok(Box::into_raw(Box::new(batch)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_count(
    batch: *const xrack_platform_winit::OpenedDocuments,
) -> usize {
    unsafe { batch.as_ref() }.map_or(0, |batch| batch.paths().len())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_path(
    batch: *const xrack_platform_winit::OpenedDocuments,
    index: usize,
    out: *mut Bytes,
) -> i32 {
    ffi(-1, || {
        let batch = unsafe { batch.as_ref() }.ok_or("Expected a document batch.")?;
        let path = batch
            .paths()
            .get(index)
            .and_then(|path| path.to_str())
            .ok_or("The document path is missing or not UTF-8.")?;
        let output = unsafe { out.as_mut() }.ok_or("Expected a document path output.")?;
        *output = Bytes {
            data: path.as_ptr(),
            size: path.len(),
        };
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_documents_drop(batch: *mut xrack_platform_winit::OpenedDocuments) {
    ffi((), || {
        if !batch.is_null() {
            drop(unsafe { Box::from_raw(batch) });
        }
        Ok(())
    });
}
