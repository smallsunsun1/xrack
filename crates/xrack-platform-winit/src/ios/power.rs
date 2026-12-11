//! Observe Foundation's power and thermal notifications.

use crate::{
    PowerStatus, ThermalState,
    power::{Sender, publish},
};
use block2::RcBlock;
use objc2::{rc::Retained, runtime::NSObject};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSOperationQueue, NSProcessInfo,
    NSProcessInfoPowerStateDidChangeNotification, NSProcessInfoThermalState,
    NSProcessInfoThermalStateDidChangeNotification,
};
use std::ptr::NonNull;

pub(crate) struct Registration {
    center: Retained<NSNotificationCenter>,
    observers: [Retained<NSObject>; 2],
}

impl Registration {
    pub(crate) fn new(sender: Sender) -> Result<Self, String> {
        MainThreadMarker::new().ok_or("Power observation requires the UIKit main thread.")?;
        // Foundation activates thermal notifications only after the initial thermal read.
        let _ = snapshot();
        let updates = sender.clone();
        let callback =
            RcBlock::new(move |_: NonNull<NSNotification>| publish(&updates, snapshot()));
        // SAFETY: Foundation retains the observer block and dispatches it on the main queue.
        // The block owns only a thread-safe sender and does not borrow this registration.
        let (center, observers) = unsafe {
            let center = NSNotificationCenter::defaultCenter();
            let queue = NSOperationQueue::mainQueue();
            let observers = [
                NSProcessInfoPowerStateDidChangeNotification,
                NSProcessInfoThermalStateDidChangeNotification,
            ]
            .map(|name| {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&queue),
                    &callback,
                )
            });
            (center, observers)
        };
        publish(&sender, snapshot());
        Ok(Self { center, observers })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        for observer in &self.observers {
            // SAFETY: Foundation returned the token when the observer was installed.
            unsafe { self.center.removeObserver(observer) };
        }
    }
}

fn snapshot() -> PowerStatus {
    // SAFETY: These are thread-safe read-only queries of the shared process info.
    unsafe {
        let info = NSProcessInfo::processInfo();
        PowerStatus {
            low_power_mode: info.isLowPowerModeEnabled(),
            thermal_state: match info.thermalState() {
                NSProcessInfoThermalState::Nominal => Some(ThermalState::Nominal),
                NSProcessInfoThermalState::Fair => Some(ThermalState::Fair),
                NSProcessInfoThermalState::Serious => Some(ThermalState::Serious),
                NSProcessInfoThermalState::Critical => Some(ThermalState::Critical),
                _ => None,
            },
        }
    }
}
