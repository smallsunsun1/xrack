use crate::credentials::Operation;
use core_foundation::{
    base::{CFType, TCFType},
    boolean::CFBoolean,
    bundle::CFBundle,
    data::CFData,
    dictionary::CFDictionary,
    string::{CFString, CFStringRef},
};
#[allow(non_upper_case_globals)]
use security_framework_sys::{
    access_control::kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
    base::{errSecDuplicateItem, errSecItemNotFound, errSecSuccess},
    item::{
        kSecAttrAccount, kSecAttrService, kSecAttrSynchronizable, kSecClass,
        kSecClassGenericPassword, kSecReturnData, kSecValueData,
    },
    keychain_item::{SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate},
};
use std::ptr;

const SERVICE_SUFFIX: &str = "xrack.credentials.v1";

// The Security bindings expose the accessibility values. This is their attribute key.
unsafe extern "C" {
    #[link_name = "kSecAttrAccessible"]
    static ACCESSIBLE: CFStringRef;
}

type Attributes = Vec<(CFString, CFType)>;

pub(crate) fn perform(name: &str, operation: Operation) -> Result<Option<Vec<u8>>, String> {
    let mut attributes = query(name)?;
    match operation {
        Operation::Read => {
            // SAFETY: Security exports the key for requesting a copy of the item data.
            attributes.push(unsafe { field(kSecReturnData, CFBoolean::from(true)) });
            let query = CFDictionary::from_CFType_pairs(&attributes);
            let mut result = ptr::null();
            // SAFETY: The query and out pointer are valid for the call.
            let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result) };
            if status == errSecItemNotFound {
                return Ok(None);
            }
            success(status)?;
            if result.is_null() {
                return Err("The iOS Keychain did not return credential data.".into());
            }
            // SAFETY: A successful copy returned a retained Core Foundation value.
            let item = unsafe { CFType::wrap_under_create_rule(result) };
            let data = item
                .downcast_into::<CFData>()
                .ok_or("The iOS Keychain returned an unexpected credential type.")?;
            Ok(Some(if data.is_empty() {
                Vec::new()
            } else {
                data.bytes().to_vec()
            }))
        }
        Operation::Write(value) => {
            let query = CFDictionary::from_CFType_pairs(&attributes);
            // SAFETY: These attribute keys and values refer to immutable Security constants.
            let data = unsafe { field(kSecValueData, CFData::from_buffer(&value)) };
            attributes.push(data.clone());
            attributes.push(unsafe {
                field(
                    ACCESSIBLE,
                    CFString::wrap_under_get_rule(kSecAttrAccessibleWhenUnlockedThisDeviceOnly),
                )
            });
            let insert = CFDictionary::from_CFType_pairs(&attributes);
            // SAFETY: All dictionaries retain their query data for the call.
            let status = unsafe { SecItemAdd(insert.as_concrete_TypeRef(), ptr::null_mut()) };
            if status == errSecDuplicateItem {
                let replacement = CFDictionary::from_CFType_pairs(&[data]);
                // SAFETY: A matching item is updated in place using the new data.
                success(unsafe {
                    SecItemUpdate(
                        query.as_concrete_TypeRef(),
                        replacement.as_concrete_TypeRef(),
                    )
                })?;
            } else {
                success(status)?;
            }
            Ok(None)
        }
        Operation::Remove => {
            let query = CFDictionary::from_CFType_pairs(&attributes);
            // SAFETY: The query is retained for the call.
            let status = unsafe { SecItemDelete(query.as_concrete_TypeRef()) };
            if status != errSecItemNotFound {
                success(status)?;
            }
            Ok(None)
        }
    }
}

fn query(name: &str) -> Result<Attributes, String> {
    let info = CFBundle::main_bundle().info_dictionary();
    let bundle = info
        .find(&CFString::from("CFBundleIdentifier"))
        .and_then(|identity| identity.downcast::<CFString>())
        .ok_or("The application has no iOS bundle identifier.")?;
    let service = CFString::from(format!("{bundle}.{SERVICE_SUFFIX}").as_str());
    // SAFETY: These keys and the generic password class are static Security constants.
    Ok(unsafe {
        vec![
            field(
                kSecClass,
                CFString::wrap_under_get_rule(kSecClassGenericPassword),
            ),
            field(kSecAttrService, service),
            field(kSecAttrAccount, CFString::from(name)),
            field(kSecAttrSynchronizable, CFBoolean::from(false)),
        ]
    })
}

// The key must be a valid CFString exported by Security.
unsafe fn field(key: CFStringRef, value: impl TCFType) -> (CFString, CFType) {
    (
        unsafe { CFString::wrap_under_get_rule(key) },
        value.into_CFType(),
    )
}

fn success(status: i32) -> Result<(), String> {
    if status == errSecSuccess {
        Ok(())
    } else {
        Err(format!("iOS Keychain failed (OSStatus {status})."))
    }
}
