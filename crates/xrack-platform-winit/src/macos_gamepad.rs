use block2::{Block, RcBlock};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_foundation::{NSArray, NSString};
use std::sync::Arc;
use xrack_runtime::{GamepadEvent, scene3d::Vector3D};

type ProfileHandler = Block<dyn Fn(*mut AnyObject, *mut AnyObject)>;

pub(crate) struct Message {
    pub epoch: u64,
    pub change: Change,
}

pub(crate) enum Change {
    Connected,
    Disconnected(usize),
    Sample(GamepadEvent),
}

pub(crate) struct Monitor {
    controller_class: &'static AnyClass,
    observers: Observers,
    devices: Vec<Device>,
    next_id: i64,
    post: Arc<dyn Fn(Change) + Send + Sync>,
}

struct Observers {
    center: Retained<AnyObject>,
    tokens: Vec<Retained<AnyObject>>,
}

impl Drop for Observers {
    fn drop(&mut self) {
        for token in &self.tokens {
            // These tokens are the registrations on this notification center.
            unsafe { msg_send![&*self.center, removeObserver: &**token] }
        }
    }
}

struct Device {
    controller: Retained<AnyObject>,
    profile: Retained<AnyObject>,
    last: GamepadEvent,
    #[cfg(test)]
    handler: RcBlock<dyn Fn(*mut AnyObject, *mut AnyObject)>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // GCExtendedGamepad accepts nil to remove the input handler.
        unsafe {
            msg_send![&*self.profile, setValueChangedHandler: std::ptr::null::<ProfileHandler>()]
        }
    }
}

fn controller_class() -> Option<&'static AnyClass> {
    if let Some(class) = AnyClass::get(c"GCController") {
        return Some(class);
    }
    let path = NSString::from_str("/System/Library/Frameworks/GameController.framework");
    // Use the OS framework only when a window subscribes to input.
    let bundle: Option<Retained<AnyObject>> =
        unsafe { msg_send![class!(NSBundle), bundleWithPath: &*path] };
    if let Some(bundle) = bundle {
        let _: Bool = unsafe { msg_send![&*bundle, load] };
    }
    AnyClass::get(c"GCController")
}

impl Monitor {
    pub(crate) fn new(post: impl Fn(Change) + Send + Sync + 'static) -> Option<Self> {
        let controller_class = controller_class()?;
        let post: Arc<dyn Fn(Change) + Send + Sync> = Arc::new(post);
        // Deliver topology notifications on the same main queue as GCController
        // value changes. The blocks only enqueue events and never enter DSL code.
        let center: Retained<AnyObject> =
            unsafe { msg_send![class!(NSNotificationCenter), defaultCenter] };
        let queue: Retained<AnyObject> = unsafe { msg_send![class!(NSOperationQueue), mainQueue] };
        let mut observers = Observers {
            center,
            tokens: Vec::new(),
        };
        for (notification, connected) in [
            ("GCControllerDidConnectNotification", true),
            ("GCControllerDidDisconnectNotification", false),
        ] {
            let post = post.clone();
            let block = RcBlock::new(move |note: *mut AnyObject| {
                if connected {
                    post(Change::Connected);
                } else if let Some(note) = unsafe { note.as_ref() } {
                    // The object of this notification is the disconnected GCController.
                    let controller: *mut AnyObject = unsafe { msg_send![note, object] };
                    post(Change::Disconnected(controller as usize));
                }
            });
            let name = NSString::from_str(notification);
            let token: Retained<AnyObject> = unsafe {
                msg_send![&*observers.center,
                    addObserverForName: &*name,
                    object: std::ptr::null::<AnyObject>(),
                    queue: &*queue,
                    usingBlock: &*block]
            };
            observers.tokens.push(token);
        }
        Some(Self {
            controller_class,
            observers,
            devices: Vec::new(),
            next_id: 0,
            post,
        })
    }

    pub(crate) fn discover(&mut self) -> Vec<GamepadEvent> {
        // The controller class returns an immutable array of currently connected devices.
        let controllers: Retained<NSArray<AnyObject>> =
            unsafe { msg_send![self.controller_class, controllers] };
        let mut updates = Vec::new();
        for index in 0..controllers.count() {
            let controller = controllers.objectAtIndex(index);
            if let Some(initial) = self.attach(controller) {
                updates.push(initial);
            }
        }
        updates
    }

    fn attach(&mut self, controller: Retained<AnyObject>) -> Option<GamepadEvent> {
        if self
            .devices
            .iter()
            .any(|known| Retained::as_ptr(&known.controller) == Retained::as_ptr(&controller))
        {
            return None;
        }
        let profile: Option<Retained<AnyObject>> =
            unsafe { msg_send![&*controller, extendedGamepad] };
        let profile = profile?;
        let device = self.next_id.checked_add(1)?;
        self.next_id = device;
        let post = self.post.clone();
        let block = RcBlock::new(move |profile: *mut AnyObject, _element: *mut AnyObject| {
            if let Some(profile) = unsafe { profile.as_ref() } {
                post(Change::Sample(sample(profile, device)));
            }
        });
        // Game Controller is the sole producer of profile callbacks. The API
        // copies the block, and the profile is retained for the subscription.
        let () = unsafe { msg_send![&*profile, setValueChangedHandler: &*block] };
        let last = sample(&profile, device);
        self.devices.push(Device {
            controller,
            profile,
            last,
            #[cfg(test)]
            handler: block,
        });
        Some(last)
    }

    pub(crate) fn update(&mut self, change: Change, mut deliver: impl FnMut(GamepadEvent)) {
        match change {
            Change::Connected => self.discover().into_iter().for_each(deliver),
            Change::Disconnected(pointer) => {
                let device = self
                    .devices
                    .iter()
                    .position(|device| Retained::as_ptr(&device.controller) as usize == pointer)
                    .map(|index| self.devices.remove(index));
                if let Some(device) = device {
                    deliver(GamepadEvent::disconnected(device.last.device));
                }
            }
            Change::Sample(event) => {
                let changed = self
                    .devices
                    .iter_mut()
                    .find(|device| device.last.device == event.device)
                    .filter(|device| device.last != event);
                if let Some(device) = changed {
                    device.last = event;
                    deliver(event);
                }
            }
        }
    }

    pub(crate) fn stop(self) -> Vec<GamepadEvent> {
        drop(self.observers);
        self.devices
            .into_iter()
            .map(|device| GamepadEvent::disconnected(device.last.device))
            .collect()
    }
}

fn stick(direction: *mut AnyObject) -> Vector3D {
    // GCControllerDirectionPad reports Y positive upwards.
    let Some(direction) = (unsafe { direction.as_ref() }) else {
        return Vector3D::default();
    };
    let x = unsafe { msg_send![direction, xAxis] };
    let y = unsafe { msg_send![direction, yAxis] };
    Vector3D::new(value(x, -1.0, 1.0), -value(y, -1.0, 1.0), 0.0)
}

fn value(element: *mut AnyObject, min: f64, max: f64) -> f64 {
    let Some(element) = (unsafe { element.as_ref() }) else {
        return 0.0;
    };
    let value: f32 = unsafe { msg_send![element, value] };
    if value.is_finite() {
        f64::from(value).clamp(min, max)
    } else {
        0.0
    }
}

fn pressed(element: *mut AnyObject) -> bool {
    unsafe { element.as_ref() }.is_some_and(|element| {
        let pressed: Bool = unsafe { msg_send![element, isPressed] };
        pressed.as_bool()
    })
}

fn sample(profile: &AnyObject, device: i64) -> GamepadEvent {
    // The profile is a GCExtendedGamepad. Optional elements may be nil.
    let left: *mut AnyObject = unsafe { msg_send![profile, leftThumbstick] };
    let right: *mut AnyObject = unsafe { msg_send![profile, rightThumbstick] };
    let dpad: *mut AnyObject = unsafe { msg_send![profile, dpad] };
    let left_trigger = unsafe { msg_send![profile, leftTrigger] };
    let right_trigger = unsafe { msg_send![profile, rightTrigger] };
    let button_states = [
        pressed(unsafe { msg_send![profile, buttonA] }),
        pressed(unsafe { msg_send![profile, buttonB] }),
        pressed(unsafe { msg_send![profile, buttonX] }),
        pressed(unsafe { msg_send![profile, buttonY] }),
        pressed(unsafe { msg_send![profile, leftShoulder] }),
        pressed(unsafe { msg_send![profile, rightShoulder] }),
        pressed(unsafe { msg_send![profile, leftThumbstickButton] }),
        pressed(unsafe { msg_send![profile, rightThumbstickButton] }),
        pressed(unsafe { msg_send![profile, buttonMenu] }),
        pressed(unsafe { msg_send![profile, buttonOptions] }),
        pressed(unsafe { msg_send![dpad, up] }),
        pressed(unsafe { msg_send![dpad, down] }),
        pressed(unsafe { msg_send![dpad, left] }),
        pressed(unsafe { msg_send![dpad, right] }),
        pressed(left_trigger),
        pressed(right_trigger),
    ];
    let buttons = button_states
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, down)| mask | (i64::from(down) << bit));
    GamepadEvent {
        device,
        connected: true,
        left_stick: stick(left),
        right_stick: stick(right),
        buttons,
        left_trigger: value(left_trigger, 0.0, 1.0),
        right_trigger: value(right_trigger, 0.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn macos_snapshot_reports_sticks_buttons_triggers_and_disconnect() {
        let posted = Arc::new(Mutex::new(Vec::new()));
        let pending = posted.clone();
        let mut monitor = Monitor::new(move |change| pending.lock().unwrap().push(change))
            .expect("GameController framework");
        let controller: Retained<AnyObject> =
            unsafe { msg_send![monitor.controller_class, controllerWithExtendedGamepad] };
        let identity = Retained::as_ptr(&controller) as usize;
        let neutral = monitor.attach(controller).expect("extended profile");
        assert_eq!(neutral.device, 1);
        assert!(neutral.connected);
        assert_eq!(neutral.buttons, 0);
        assert_eq!(neutral.left_stick, Vector3D::default());
        {
            let device = &monitor.devices[0];
            let profile = &*device.profile;
            let left: Retained<AnyObject> = unsafe { msg_send![profile, leftThumbstick] };
            let right: Retained<AnyObject> = unsafe { msg_send![profile, rightThumbstick] };
            let button: Retained<AnyObject> = unsafe { msg_send![profile, buttonA] };
            let trigger: Retained<AnyObject> = unsafe { msg_send![profile, rightTrigger] };
            unsafe {
                let () = msg_send![&*left, setValueForXAxis: 0.5_f32, yAxis: -0.25_f32];
                let () = msg_send![&*right, setValueForXAxis: -0.5_f32, yAxis: 0.125_f32];
                let () = msg_send![&*button, setValue: 1.0_f32];
                let () = msg_send![&*trigger, setValue: 0.75_f32];
            }
            // Drive the installed block synchronously. GameController schedules
            // its own deliveries on the main queue, outside this test thread.
            device.handler.call((
                Retained::as_ptr(&device.profile).cast_mut(),
                std::ptr::null_mut(),
            ));
        }
        let mut delivered = Vec::new();
        let changes = std::mem::take(&mut *posted.lock().unwrap());
        for change in changes {
            monitor.update(change, |event| delivered.push(event));
        }
        let moved = *delivered.last().expect("sample delivered");
        assert_eq!(moved.left_stick, Vector3D::new(0.5, 0.25, 0.0));
        assert_eq!(moved.right_stick, Vector3D::new(-0.5, -0.125, 0.0));
        assert_eq!(moved.right_trigger, 0.75);
        assert_eq!(moved.buttons & 1, 1);
        let before = delivered.len();
        monitor.update(Change::Sample(moved), |event| delivered.push(event));
        assert_eq!(delivered.len(), before);
        monitor.update(Change::Disconnected(identity), |event| {
            delivered.push(event)
        });
        assert_eq!(delivered.last(), Some(&GamepadEvent::disconnected(1)));
        monitor.update(Change::Sample(moved), |event| delivered.push(event));
        assert_eq!(delivered.len(), before + 1);
        let replacement: Retained<AnyObject> =
            unsafe { msg_send![monitor.controller_class, controllerWithExtendedGamepad] };
        assert_eq!(monitor.attach(replacement).unwrap().device, 2);
        assert_eq!(monitor.stop(), [GamepadEvent::disconnected(2)]);
    }
}
