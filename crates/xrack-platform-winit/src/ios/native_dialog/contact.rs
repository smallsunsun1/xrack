use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::{
    ContactField, SelectedContact,
    contact_selection::{Request, Selection},
};
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_class, extern_protocol,
    msg_send, msg_send_id,
    mutability::{IsMainThreadOnly, MainThreadOnly},
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

#[link(name = "Contacts", kind = "framework")]
unsafe extern "C" {
    static CNContactPhoneNumbersKey: &'static NSString;
    static CNContactEmailAddressesKey: &'static NSString;
    static CNContactGivenNameKey: &'static NSString;
    static CNContactFamilyNameKey: &'static NSString;
}

#[link(name = "ContactsUI", kind = "framework")]
unsafe extern "C" {}

extern_class!(
    struct CNContactPickerViewController;
    unsafe impl ClassType for CNContactPickerViewController {
        type Super = UIViewController;
        type Mutability = MainThreadOnly;
    }
);

extern_protocol!(
    unsafe trait CNContactPickerDelegate: NSObjectProtocol + IsMainThreadOnly {
        #[method(contactPickerDidCancel:)]
        unsafe fn did_cancel(&self, picker: &CNContactPickerViewController);

        #[method(contactPicker:didSelectContactProperty:)]
        unsafe fn did_pick(&self, picker: &CNContactPickerViewController, property: &AnyObject);
    }

    unsafe impl ProtocolType for dyn CNContactPickerDelegate {}
);

struct DelegateState {
    field: ContactField,
    reply: Cell<Option<oneshot::Sender<Selection>>>,
}

declare_class!(
    struct ContactDelegate;

    unsafe impl ClassType for ContactDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackContactDelegate";
    }

    impl DeclaredClass for ContactDelegate {
        type Ivars = DelegateState;
    }

    unsafe impl NSObjectProtocol for ContactDelegate {}

    unsafe impl CNContactPickerDelegate for ContactDelegate {
        #[method(contactPickerDidCancel:)]
        fn did_cancel(&self, _: &CNContactPickerViewController) {
            self.send(Ok(None));
        }

        #[method(contactPicker:didSelectContactProperty:)]
        fn did_pick(&self, _: &CNContactPickerViewController, property: &AnyObject) {
            self.send(read_property(property, self.ivars().field).map(Some));
        }
    }
);

impl ContactDelegate {
    fn send(&self, result: Selection) {
        if let Some(reply) = self.ivars().reply.take() {
            let _ = reply.send(result);
        }
    }
}

pub(crate) async fn select_contact(mut request: Request, window: Arc<Window>, queue: ModalQueue) {
    let selection = pick(&window, queue, &mut request).await;
    let _ = request.reply.send(selection);
}

async fn pick(window: &Window, queue: ModalQueue, request: &mut Request) -> Selection {
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(None);
    };
    let (main, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let delegate = main.alloc::<ContactDelegate>().set_ivars(DelegateState {
        field: request.field,
        reply: Cell::new(Some(send)),
    });
    // SAFETY: All UIKit values are created and configured on the window's main thread.
    let (picker, delegate) = unsafe {
        let delegate: Retained<ContactDelegate> = msg_send_id![super(delegate), init];
        let picker: Retained<CNContactPickerViewController> =
            msg_send_id![main.alloc::<CNContactPickerViewController>(), init];
        let protocol: &ProtocolObject<dyn CNContactPickerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let key = field_key(request.field);
        let keys = NSArray::from_vec(vec![NSString::from_str(&key.to_string())]);
        let enabled_format = NSString::from_str("%K.@count > 0");
        let property_format = NSString::from_str("key == %@");
        let enabled: Retained<AnyObject> = msg_send_id![class!(NSPredicate),
            predicateWithFormat: &*enabled_format, argumentArray: &*keys];
        let no_whole_contact: Retained<AnyObject> =
            msg_send_id![class!(NSPredicate), predicateWithValue: Bool::NO];
        let property: Retained<AnyObject> = msg_send_id![class!(NSPredicate),
            predicateWithFormat: &*property_format, argumentArray: &*keys];
        let _: () = msg_send![&*picker, setDelegate: protocol];
        let _: () = msg_send![&*picker, setDisplayedPropertyKeys: &*keys];
        let _: () = msg_send![&*picker, setPredicateForEnablingContact: &*enabled];
        let _: () = msg_send![&*picker, setPredicateForSelectionOfContact: &*no_whole_contact];
        let _: () = msg_send![&*picker, setPredicateForSelectionOfProperty: &*property];
        picker.setModalPresentationStyle(UIModalPresentationStyle::UIModalPresentationFullScreen);
        (picker, delegate)
    };
    let selected = present_panel(
        &host,
        &picker,
        until_canceled(request.reply.closed(), receive),
    )
    .await;
    drop(delegate);
    match selected {
        Some(selected) => selected.map_err(|_| "The system contact picker closed.".to_owned())?,
        None => Ok(None),
    }
}

fn field_key(field: ContactField) -> &'static NSString {
    // SAFETY: These are immutable NSString constants from the Contacts framework.
    unsafe {
        match field {
            ContactField::Phone => CNContactPhoneNumbersKey,
            ContactField::Email => CNContactEmailAddressesKey,
        }
    }
}

fn read_property(property: &AnyObject, field: ContactField) -> Result<SelectedContact, String> {
    // SAFETY: ContactsUI provides a live CNContactProperty while calling its delegate.
    unsafe {
        let key: Retained<NSString> = msg_send_id![property, key];
        if !key.isEqualToString(field_key(field)) {
            return Err("The contact picker returned a different property.".into());
        }
        let value: Option<Retained<AnyObject>> = msg_send_id![property, value];
        let value = value.ok_or("The contact picker returned an empty property.")?;
        let value = match field {
            ContactField::Phone => {
                let valid: Bool = msg_send![&*value, isKindOfClass: class!(CNPhoneNumber)];
                if !valid.as_bool() {
                    return Err("The contact picker returned an invalid phone number.".into());
                }
                let number: Retained<NSString> = msg_send_id![&*value, stringValue];
                number.to_string()
            }
            ContactField::Email => {
                let valid: Bool = msg_send![&*value, isKindOfClass: class!(NSString)];
                if !valid.as_bool() {
                    return Err("The contact picker returned an invalid email address.".into());
                }
                Retained::<AnyObject>::cast::<NSString>(value).to_string()
            }
        };
        if value.trim().is_empty() {
            return Err("The selected contact property is empty.".into());
        }
        let contact: Retained<AnyObject> = msg_send_id![property, contact];
        Ok(SelectedContact {
            name: display_name(&contact),
            value,
        })
    }
}

fn display_name(contact: &AnyObject) -> String {
    // SAFETY: The picker supplies a CNContact. Check the available keys before reading
    // properties because the system can return a contact with only some fields loaded.
    unsafe {
        let descriptor: Retained<AnyObject> =
            msg_send_id![class!(CNContactFormatter), descriptorForRequiredKeysForStyle: 0isize];
        let keys = NSArray::from_vec(vec![descriptor]);
        let available: Bool = msg_send![contact, areKeysAvailable: &*keys];
        if available.as_bool() {
            let name: Option<Retained<NSString>> = msg_send_id![class!(CNContactFormatter),
                stringFromContact: contact, style: 0isize];
            if let Some(name) = name {
                return name.to_string();
            }
        }
        let given: Bool = msg_send![contact, isKeyAvailable: CNContactGivenNameKey];
        let family: Bool = msg_send![contact, isKeyAvailable: CNContactFamilyNameKey];
        let mut names = Vec::new();
        if given.as_bool() {
            let given: Retained<NSString> = msg_send_id![contact, givenName];
            names.push(given.to_string());
        }
        if family.as_bool() {
            let family: Retained<NSString> = msg_send_id![contact, familyName];
            names.push(family.to_string());
        }
        names.retain(|name| !name.is_empty());
        names.join(" ")
    }
}
