use crate::{
    LocationAuthorization, LocationFix, PermissionStatus,
    ios::{native_dialog::ModalQueue, permissions::has_usage_description},
    location::{LocationSample, LocationSink},
    native_dialog::until_canceled,
    permission::{Operation, Request},
};
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send, msg_send_id,
    mutability::MainThreadOnly,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_location::{
    CLAuthorizationStatus, CLError, CLLocation, CLLocationManager, CLLocationManagerDelegate,
    kCLDistanceFilterNone, kCLErrorDomain, kCLLocationAccuracyBest,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSError};
use objc2_ui_kit::{UIApplication, UIApplicationState};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::oneshot;

pub(super) async fn permission(
    request: &mut Request,
    queue: ModalQueue,
) -> Result<PermissionStatus, String> {
    let (main, manager) = location_manager()?;
    let status = authorization_status(&manager)?;
    if request.operation == Operation::Query || status != PermissionStatus::Undetermined {
        return Ok(status);
    }
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Err("The location permission request was canceled.".into());
    };
    let status = authorization_status(&manager)?;
    if status != PermissionStatus::Undetermined {
        return Ok(status);
    }
    require_active(main)?;
    let (send, receive) = oneshot::channel();
    let session = Session::new(
        main,
        manager,
        Callback::Authorization(Cell::new(Some(send))),
    );
    // SAFETY: The foreground app has a location usage description, and Core
    // Location will deliver the user's decision to the delegate on this run loop.
    unsafe { session.manager.requestWhenInUseAuthorization() };
    receive
        .await
        .map_err(|_| "iOS did not return location authorization.")?
}

pub(crate) async fn current() -> Result<LocationFix, String> {
    let (main, manager) = authorized_manager()?;
    let (send, receive) = oneshot::channel();
    let session = Session::new(main, manager, Callback::Fix(Cell::new(Some(send))));
    // SAFETY: The app has location permission and the delegate implements both
    // one-shot result callbacks. Core Location honors the user's accuracy choice.
    unsafe {
        session.manager.setDesiredAccuracy(kCLLocationAccuracyBest);
        session.manager.requestLocation();
    }
    receive
        .await
        .map_err(|_| "iOS did not return a location.")?
}

pub(crate) async fn watch(distance: f32, updates: LocationSink) -> Result<(), String> {
    let (main, manager) = authorized_manager()?;
    let (finished, end) = oneshot::channel();
    let session = Session::new(
        main,
        manager,
        Callback::Watch {
            updates,
            finished: RefCell::new(Some(finished)),
        },
    );
    // SAFETY: The app has foreground permission and the session owns the delegate
    // on the main run loop until this future completes or is dropped.
    unsafe {
        session.manager.setDesiredAccuracy(kCLLocationAccuracyBest);
        session.manager.setDistanceFilter(if distance == 0.0 {
            kCLDistanceFilterNone
        } else {
            f64::from(distance)
        });
        session.manager.startUpdatingLocation();
    }
    Err(end
        .await
        .map_err(|_| "iOS ended the location subscription.")?)
}

fn authorized_manager() -> Result<(MainThreadMarker, Retained<CLLocationManager>), String> {
    let (main, manager) = location_manager()?;
    require_active(main)?;
    if authorization_status(&manager)? != PermissionStatus::Granted {
        return Err("Location permission has not been granted.".into());
    }
    Ok((main, manager))
}

fn require_active(main: MainThreadMarker) -> Result<(), String> {
    // SAFETY: UIKit application state is read on the owning main thread.
    if unsafe { UIApplication::sharedApplication(main).applicationState() }
        != UIApplicationState::Active
    {
        return Err("Request a location from the active application.".into());
    }
    Ok(())
}

fn location_manager() -> Result<(MainThreadMarker, Retained<CLLocationManager>), String> {
    let main =
        MainThreadMarker::new().ok_or("Location requests must run on the iOS main thread.")?;
    if !has_usage_description("NSLocationWhenInUseUsageDescription") {
        return Err(
            "Add a nonempty NSLocationWhenInUseUsageDescription to the application's Info.plist."
                .into(),
        );
    }
    // SAFETY: The manager is created and used on the application's main run loop.
    Ok((main, unsafe { CLLocationManager::new() }))
}

fn authorization_status(manager: &CLLocationManager) -> Result<PermissionStatus, String> {
    // SAFETY: The location manager belongs to this run loop.
    match unsafe { manager.authorizationStatus() } {
        CLAuthorizationStatus::kCLAuthorizationStatusNotDetermined => {
            Ok(PermissionStatus::Undetermined)
        }
        CLAuthorizationStatus::kCLAuthorizationStatusRestricted => Ok(PermissionStatus::Restricted),
        CLAuthorizationStatus::kCLAuthorizationStatusDenied => Ok(PermissionStatus::Denied),
        CLAuthorizationStatus::kCLAuthorizationStatusAuthorizedAlways
        | CLAuthorizationStatus::kCLAuthorizationStatusAuthorizedWhenInUse => {
            Ok(PermissionStatus::Granted)
        }
        status => Err(format!(
            "Unexpected iOS location authorization status {}.",
            status.0
        )),
    }
}

pub(crate) fn authorization() -> Result<LocationAuthorization, String> {
    let (_, manager) = location_manager()?;
    Ok(match authorization_status(&manager)? {
        PermissionStatus::Undetermined => LocationAuthorization::Undetermined,
        PermissionStatus::Restricted => LocationAuthorization::Restricted,
        PermissionStatus::Denied => LocationAuthorization::Denied,
        PermissionStatus::Granted => {
            // SAFETY: Core Location exposes CLAccuracyAuthorization as an NSInteger.
            let accuracy: isize = unsafe { msg_send![&*manager, accuracyAuthorization] };
            if accuracy == 0 {
                LocationAuthorization::Precise
            } else {
                LocationAuthorization::Approximate
            }
        }
    })
}

struct Session {
    manager: Retained<CLLocationManager>,
    _delegate: Retained<LocationDelegate>,
}

impl Session {
    fn new(
        main: MainThreadMarker,
        manager: Retained<CLLocationManager>,
        callback: Callback,
    ) -> Self {
        let delegate = main.alloc::<LocationDelegate>().set_ivars(callback);
        // SAFETY: NSObject initializes the delegate after its ivars have been set.
        let delegate: Retained<LocationDelegate> = unsafe { msg_send_id![super(delegate), init] };
        // SAFETY: The session keeps the delegate alive until it detaches it.
        unsafe { manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        Self {
            manager,
            _delegate: delegate,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: Both objects belong to the current run loop.
        unsafe {
            self.manager.setDelegate(None);
            self.manager.stopUpdatingLocation();
        }
    }
}

enum Callback {
    Authorization(Cell<Option<oneshot::Sender<Result<PermissionStatus, String>>>>),
    Fix(Cell<Option<oneshot::Sender<LocationSample>>>),
    Watch {
        updates: LocationSink,
        finished: RefCell<Option<oneshot::Sender<String>>>,
    },
}

impl Callback {
    fn fail(&self, error: String) {
        match self {
            Self::Fix(reply) => {
                if let Some(send) = reply.take() {
                    let _ = send.send(Err(error));
                }
            }
            Self::Watch { finished, .. } => {
                if let Some(send) = finished.borrow_mut().take() {
                    let _ = send.send(error);
                }
            }
            Self::Authorization(_) => {}
        }
    }
}

declare_class!(
    struct LocationDelegate;

    unsafe impl ClassType for LocationDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackLocationDelegate";
    }

    impl DeclaredClass for LocationDelegate {
        type Ivars = Callback;
    }

    unsafe impl NSObjectProtocol for LocationDelegate {}

    #[allow(non_snake_case)]
    unsafe impl CLLocationManagerDelegate for LocationDelegate {
        #[method(locationManagerDidChangeAuthorization:)]
        fn locationManagerDidChangeAuthorization(&self, manager: &CLLocationManager) {
            let status = authorization_status(manager);
            if let Callback::Authorization(reply) = self.ivars() {
                if status != Ok(PermissionStatus::Undetermined) && let Some(send) = reply.take() {
                    let _ = send.send(status);
                }
            } else if status != Ok(PermissionStatus::Granted) {
                self.ivars().fail("Location permission has been withdrawn.".into());
            }
        }

        #[method(locationManager:didUpdateLocations:)]
        fn locationManager_didUpdateLocations(&self, _manager: &CLLocationManager, locations: &NSArray<CLLocation>) {
            match self.ivars() {
                Callback::Fix(reply) => {
                    if let Some(send) = reply.take() {
                        let result = locations.last()
                            .ok_or_else(|| "iOS returned no location.".to_owned())
                            .and_then(read_fix);
                        let _ = send.send(result);
                    }
                }
                Callback::Watch { updates, finished } => {
                    // A failed subscription stays stopped while its task is being released.
                    if finished.borrow().is_some()
                        && let Some(fix) = locations.last().and_then(|location| read_fix(location).ok())
                    {
                        let _ = updates.send(Some(Ok(fix)));
                    }
                }
                Callback::Authorization(_) => {}
            }
        }

        #[method(locationManager:didFailWithError:)]
        fn locationManager_didFailWithError(&self, _manager: &CLLocationManager, error: &NSError) {
            // SAFETY: Both domains are live NSStrings on the current run loop.
            if matches!(self.ivars(), Callback::Watch { .. })
                && error.code() == CLError::kCLErrorLocationUnknown.0
                && unsafe { error.domain().isEqualToString(kCLErrorDomain) }
            {
                return;
            }
            self.ivars().fail(error.localizedDescription().to_string());
        }
    }
);

fn read_fix(location: &CLLocation) -> Result<LocationFix, String> {
    // SAFETY: Core Location keeps the immutable measurements and timestamp alive.
    let (coordinate, accuracy, timestamp) = unsafe {
        (
            location.coordinate(),
            location.horizontalAccuracy(),
            location.timestamp().timeIntervalSince1970(),
        )
    };
    let measured_at = Duration::try_from_secs_f64(timestamp)
        .ok()
        .and_then(|time| UNIX_EPOCH.checked_add(time))
        .ok_or("iOS returned an invalid location timestamp.")?;
    LocationFix::new(
        coordinate.latitude,
        coordinate.longitude,
        accuracy,
        measured_at,
    )
}
