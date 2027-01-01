use crate::c::{Bytes, Handle, ffi, handle, text};
use xrack_interpreter::Instance;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_locale(
    component: *const Handle<Instance>,
    locale: Bytes,
) -> i32 {
    ffi(-1, || {
        let context = unsafe { handle(component)? }.locale_context();
        let locale = unsafe { text(locale)? };
        if locale.is_empty() {
            context.follow_system_locale();
        } else {
            context.set_locale(locale)?;
        }
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_refresh_ios_languages(component: *const Handle<Instance>) {
    ffi((), || {
        unsafe { handle(component)? }
            .locale_context()
            .set_system_locales(xrack_platform_winit::ios_preferred_locales());
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrack_component_set_ios_application_state(
    component: *const Handle<Instance>,
    state: i32,
    notify: u8,
) {
    use xrack_runtime::{ApplicationState, ComponentExt};

    ffi((), || {
        let mut instance = unsafe { handle(component)? }.clone();
        let state = ApplicationState::from_mobile_code(state).ok_or("invalid application state")?;
        instance.publish_application_state(state, notify != 0);
        Ok(())
    });
}
