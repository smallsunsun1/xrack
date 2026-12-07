//! Network.framework's default path monitor.

use crate::{NetworkAvailability, NetworkStatus, network::publish};
use block2::{Block, RcBlock};
use std::{
    ffi::{c_char, c_void},
    ptr::{self, NonNull},
};
use tokio::sync::watch;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_set_update_handler(
        monitor: *mut c_void,
        handler: &Block<dyn Fn(*mut c_void)>,
    );
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_monitor_cancel(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> u32;
    fn nw_path_is_expensive(path: *mut c_void) -> bool;
    fn nw_path_is_constrained(path: *mut c_void) -> bool;
    fn nw_release(object: *mut c_void);
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> *mut c_void;
    fn dispatch_release(object: *mut c_void);
}

pub(crate) struct Registration(NonNull<c_void>);

impl Registration {
    pub(crate) fn new(sender: watch::Sender<NetworkStatus>) -> Result<Self, String> {
        // SAFETY: The creator returns one owned monitor reference.
        let pointer = NonNull::new(unsafe { nw_path_monitor_create() })
            .ok_or("iOS could not create a network monitor")?;
        let monitor = Self(pointer);
        // SAFETY: A null attributes pointer creates a serial dispatch queue.
        let queue = NonNull::new(unsafe {
            dispatch_queue_create(c"dev.xrack.network".as_ptr(), ptr::null())
        })
        .ok_or("iOS could not create a network monitor queue")?;
        let on_change = RcBlock::new(move |path: *mut c_void| {
            if path.is_null() {
                return;
            }
            // SAFETY: Network.framework holds the path until this block returns.
            let status = unsafe {
                match nw_path_get_status(path) {
                    1 => NetworkStatus {
                        availability: NetworkAvailability::Available,
                        metered: Some(nw_path_is_expensive(path)),
                        constrained: Some(nw_path_is_constrained(path)),
                    },
                    2 | 3 => NetworkStatus {
                        availability: NetworkAvailability::Unavailable,
                        ..NetworkStatus::default()
                    },
                    _ => NetworkStatus::default(),
                }
            };
            publish(&sender, status);
        });
        // SAFETY: The monitor retains the queue and copies the block. The block
        // captures a thread-safe channel sender and runs on the serial queue.
        unsafe {
            nw_path_monitor_set_queue(pointer.as_ptr(), queue.as_ptr());
            dispatch_release(queue.as_ptr());
            nw_path_monitor_set_update_handler(pointer.as_ptr(), &on_change);
            nw_path_monitor_start(pointer.as_ptr());
        }
        Ok(monitor)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: This registration owns the monitor. In-flight callbacks own
        // their copied block and cannot access the registration.
        unsafe {
            nw_path_monitor_cancel(self.0.as_ptr());
            nw_release(self.0.as_ptr());
        }
    }
}
