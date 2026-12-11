//! Generic password items in the macOS login keychain, for remembered
//! archive passwords (#49). This module has no AppKit dependencies and is
//! compiled into `arcforge-platform-fs`, the native layer the headless CLI
//! may use. See ../README.md.
//!
//! Items are `kSecClassGenericPassword` with the caller's service and an
//! account name, and a fixed label. The keychain locks, unlocks and asks
//! for the user's password or Touch ID itself: a call on a locked keychain
//! blocks while macOS shows its unlock prompt, so callers stay off the UI
//! thread. The secret passes through a `CFData` that CoreFoundation owns
//! and frees; ArcForge cannot zero that copy.

use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType,
};

type OSStatus = i32;

// Security/SecBase.h.
const ERR_SEC_SUCCESS: OSStatus = 0;
const ERR_SEC_USER_CANCELED: OSStatus = -128;
const ERR_SEC_NOT_AVAILABLE: OSStatus = -25291;
const ERR_SEC_AUTH_FAILED: OSStatus = -25293;
const ERR_SEC_NO_SUCH_KEYCHAIN: OSStatus = -25294;
const ERR_SEC_DUPLICATE_ITEM: OSStatus = -25299;
const ERR_SEC_ITEM_NOT_FOUND: OSStatus = -25300;
const ERR_SEC_NO_DEFAULT_KEYCHAIN: OSStatus = -25307;
const ERR_SEC_INTERACTION_NOT_ALLOWED: OSStatus = -25308;
const ERR_SEC_MISSING_ENTITLEMENT: OSStatus = -34018;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: &'static CFString;
    static kSecClassGenericPassword: &'static CFString;
    static kSecAttrService: &'static CFString;
    static kSecAttrAccount: &'static CFString;
    static kSecAttrLabel: &'static CFString;
    static kSecValueData: &'static CFString;
    static kSecReturnData: &'static CFString;
    static kSecReturnAttributes: &'static CFString;
    static kSecMatchLimit: &'static CFString;
    static kSecMatchLimitOne: &'static CFString;
    static kSecMatchLimitAll: &'static CFString;
    static kSecUseAuthenticationUI: &'static CFString;
    static kSecUseAuthenticationUIFail: &'static CFString;

    fn SecItemAdd(attributes: &CFDictionary, result: *mut *const c_void) -> OSStatus;
    fn SecItemCopyMatching(query: &CFDictionary, result: *mut *const c_void) -> OSStatus;
    fn SecItemUpdate(query: &CFDictionary, attributes: &CFDictionary) -> OSStatus;
    fn SecItemDelete(query: &CFDictionary) -> OSStatus;
}

/// Why a keychain call failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KeychainError {
    /// Locked, and the unlock prompt was canceled or could not be shown.
    Locked,
    /// No keychain to use, such as no default keychain.
    Unavailable(String),
    /// Another error, with its `OSStatus`.
    Failed(String),
}

/// What an `OSStatus` other than success and item-not-found means.
pub fn classify(status: OSStatus) -> KeychainError {
    match status {
        ERR_SEC_USER_CANCELED | ERR_SEC_AUTH_FAILED | ERR_SEC_INTERACTION_NOT_ALLOWED => {
            KeychainError::Locked
        }
        ERR_SEC_NOT_AVAILABLE
        | ERR_SEC_NO_SUCH_KEYCHAIN
        | ERR_SEC_NO_DEFAULT_KEYCHAIN
        | ERR_SEC_MISSING_ENTITLEMENT => {
            KeychainError::Unavailable(format!("the keychain answered OSStatus {status}"))
        }
        status => KeychainError::Failed(format!("the keychain answered OSStatus {status}")),
    }
}

/// The keychain items of one service.
pub struct Keychain {
    // Plain strings, made into CFStrings for each call, so the store can be
    // shared between threads.
    service: String,
    label: String,
    /// macOS may show its unlock prompt; tests turn it off.
    prompts: bool,
}

/// One pair of a query dictionary.
type Pair<'a> = (&'a CFString, &'a CFType);

fn dictionary(pairs: &[Pair<'_>]) -> CFRetained<CFDictionary<CFString, CFType>> {
    let keys: Vec<&CFString> = pairs.iter().map(|(key, _)| *key).collect();
    let values: Vec<&CFType> = pairs.iter().map(|(_, value)| *value).collect();
    CFDictionary::from_slices(&keys, &values)
}

/// A constant of the Security framework.
fn constant(value: &'static &'static CFString) -> &'static CFString {
    value
}

impl Keychain {
    /// The items of `service`, created with `label` as their name.
    pub fn new(service: &str, label: &str) -> Self {
        Self {
            service: service.to_owned(),
            label: label.to_owned(),
            prompts: true,
        }
    }

    /// Fail with [`KeychainError::Locked`] where macOS would ask the user
    /// to unlock the keychain, so a test never shows a dialog.
    pub fn without_prompts(mut self) -> Self {
        self.prompts = false;
        self
    }

    /// The pairs of a search for the service's items, and one account if
    /// given.
    fn query<'a>(&self, service: &'a CFString, account: Option<&'a CFString>) -> Vec<Pair<'a>> {
        let mut pairs = Self::attributes(service, account);
        if !self.prompts {
            // SAFETY: As in `attributes`.
            let (key, fail) = unsafe {
                (
                    constant(&kSecUseAuthenticationUI),
                    constant(&kSecUseAuthenticationUIFail),
                )
            };
            pairs.push((key, fail.as_ref()));
        }
        pairs
    }

    /// The pairs naming the service's items, and one account if given.
    fn attributes<'a>(service_name: &'a CFString, account: Option<&'a CFString>) -> Vec<Pair<'a>> {
        // SAFETY: The Security framework's constants are immutable
        // CFStrings that live as long as the process.
        let (class, generic, service, account_key) = unsafe {
            (
                constant(&kSecClass),
                constant(&kSecClassGenericPassword),
                constant(&kSecAttrService),
                constant(&kSecAttrAccount),
            )
        };
        let mut pairs: Vec<Pair<'a>> =
            vec![(class, generic.as_ref()), (service, service_name.as_ref())];
        if let Some(account) = account {
            pairs.push((account_key, account.as_ref()));
        }
        pairs
    }

    /// The secret stored for `account`, or `None`.
    pub fn read(&self, account: &str) -> Result<Option<Vec<u8>>, KeychainError> {
        let account = CFString::from_str(account);
        let service = CFString::from_str(&self.service);
        let mut pairs = self.query(&service, Some(&account));
        // SAFETY: As in `query`.
        let (return_data, limit, one) = unsafe {
            (
                constant(&kSecReturnData),
                constant(&kSecMatchLimit),
                constant(&kSecMatchLimitOne),
            )
        };
        pairs.push((return_data, CFBoolean::new(true).as_ref()));
        pairs.push((limit, one.as_ref()));
        let query = dictionary(&pairs);
        let mut result: *const c_void = ptr::null();
        // SAFETY: `query` is a valid dictionary for the call, and `result`
        // a writable pointer that receives a +1 reference on success.
        let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut result) };
        let result = owned(result);
        match status {
            ERR_SEC_SUCCESS => {
                let data = result
                    .ok_or_else(|| KeychainError::Failed("the keychain returned no data".into()))?
                    .downcast::<CFData>()
                    .map_err(|_| KeychainError::Failed("the keychain returned no data".into()))?;
                Ok(Some(data.to_vec()))
            }
            ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            status => Err(classify(status)),
        }
    }

    /// Store `secret` for `account`, replacing an earlier one.
    pub fn write(&self, account: &str, secret: &[u8]) -> Result<(), KeychainError> {
        let account = CFString::from_str(account);
        let service = CFString::from_str(&self.service);
        let data = CFData::from_bytes(secret);
        // SAFETY: As in `query`.
        let (value, label) = unsafe { (constant(&kSecValueData), constant(&kSecAttrLabel)) };
        let query = dictionary(&self.query(&service, Some(&account)));
        let update = dictionary(&[(value, data.as_ref())]);
        // SAFETY: Both dictionaries are valid for the call.
        let status = unsafe { SecItemUpdate(query.as_opaque(), update.as_opaque()) };
        match status {
            ERR_SEC_SUCCESS => return Ok(()),
            ERR_SEC_ITEM_NOT_FOUND => {}
            status => return Err(classify(status)),
        }
        let mut pairs = Self::attributes(&service, Some(&account));
        let item_label = CFString::from_str(&self.label);
        pairs.push((label, item_label.as_ref()));
        pairs.push((value, data.as_ref()));
        let attributes = dictionary(&pairs);
        // SAFETY: `attributes` is valid for the call; a null result asks
        // for no reference back.
        match unsafe { SecItemAdd(attributes.as_opaque(), ptr::null_mut()) } {
            ERR_SEC_SUCCESS => Ok(()),
            // Added by another process between the two calls: update it.
            ERR_SEC_DUPLICATE_ITEM => {
                // SAFETY: As above.
                match unsafe { SecItemUpdate(query.as_opaque(), update.as_opaque()) } {
                    ERR_SEC_SUCCESS => Ok(()),
                    status => Err(classify(status)),
                }
            }
            status => Err(classify(status)),
        }
    }

    /// Remove the item for `account`; whether there was one.
    pub fn delete(&self, account: &str) -> Result<bool, KeychainError> {
        let account = CFString::from_str(account);
        let service = CFString::from_str(&self.service);
        let query = dictionary(&self.query(&service, Some(&account)));
        // SAFETY: `query` is valid for the call.
        match unsafe { SecItemDelete(query.as_opaque()) } {
            ERR_SEC_SUCCESS => Ok(true),
            ERR_SEC_ITEM_NOT_FOUND => Ok(false),
            status => Err(classify(status)),
        }
    }

    /// The accounts of the service's items. Reading attributes reads no
    /// secret.
    pub fn accounts(&self) -> Result<Vec<String>, KeychainError> {
        let service = CFString::from_str(&self.service);
        let mut pairs = self.query(&service, None);
        // SAFETY: As in `query`.
        let (attributes, limit, all, account_key) = unsafe {
            (
                constant(&kSecReturnAttributes),
                constant(&kSecMatchLimit),
                constant(&kSecMatchLimitAll),
                constant(&kSecAttrAccount),
            )
        };
        pairs.push((attributes, CFBoolean::new(true).as_ref()));
        pairs.push((limit, all.as_ref()));
        let query = dictionary(&pairs);
        let mut result: *const c_void = ptr::null();
        // SAFETY: As in `read`.
        let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut result) };
        let result = owned(result);
        match status {
            ERR_SEC_SUCCESS => {}
            ERR_SEC_ITEM_NOT_FOUND => return Ok(Vec::new()),
            status => return Err(classify(status)),
        }
        let unexpected = || KeychainError::Failed("the keychain returned no list".into());
        let items = result
            .ok_or_else(unexpected)?
            .downcast::<CFArray>()
            .map_err(|_| unexpected())?;
        // SAFETY: With kSecReturnAttributes and kSecMatchLimitAll the
        // result is an array of attribute dictionaries keyed by CFString.
        let items: &CFArray<CFDictionary> = unsafe { items.cast_unchecked() };
        let mut accounts = Vec::new();
        for index in 0..items.len() {
            let Some(item) = items.get(index) else {
                continue;
            };
            // SAFETY: Attribute dictionaries have CFString keys and CFType
            // values.
            let item: &CFDictionary<CFString, CFType> = unsafe { item.cast_unchecked() };
            if let Some(account) = item
                .get(account_key)
                .and_then(|value| value.downcast::<CFString>().ok())
            {
                accounts.push(account.to_string());
            }
        }
        Ok(accounts)
    }

    /// Remove every item of the service; how many were removed.
    pub fn delete_all(&self) -> Result<usize, KeychainError> {
        let mut removed = 0;
        for account in self.accounts()? {
            if self.delete(&account)? {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Take ownership of a +1 reference a Security call returned.
fn owned(result: *const c_void) -> Option<CFRetained<CFType>> {
    NonNull::new(result.cast_mut().cast::<CFType>()).map(|pointer| {
        // SAFETY: SecItemCopyMatching returns its result with a +1
        // reference that the caller releases; CFRetained releases it once.
        unsafe { CFRetained::from_raw(pointer) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_map_to_locked_unavailable_or_failed() {
        for locked in [-128, -25293, -25308] {
            assert_eq!(classify(locked), KeychainError::Locked);
        }
        for missing in [-25291, -25294, -25307, -34018] {
            assert!(matches!(classify(missing), KeychainError::Unavailable(_)));
        }
        assert!(matches!(classify(-50), KeychainError::Failed(reason) if reason.contains("-50")));
    }
}
