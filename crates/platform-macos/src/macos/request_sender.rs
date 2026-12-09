//! Who sent a Quick Look request: ArcForge accepts the Open in ArcForge
//! URL only from its own Quick Look extension.
//!
//! The URL event carries the sender's audit token (`keySenderAuditTokenAttr`),
//! which the system fills in from the sending process, or, when Launch
//! Services relays an open, from the process that asked for it. The Security
//! framework turns the token into that process's code. The sender is
//! ArcForge's extension when all of these hold:
//!
//! - the code is valid, has the extension's identifier and, when ArcForge
//!   itself is signed by a team (Developer ID), is signed by the same team
//!   through an Apple-anchored certificate;
//! - its bundle is `Contents/PlugIns/ArcForgeQuickLook.appex` of the running
//!   ArcForge.app, by its real path;
//! - its code directory hash (`kSecCodeInfoUnique`) is that of the extension
//!   in this bundle, and its team, or the lack of one under ad hoc signing,
//!   is ArcForge's.
//!
//! An extension of another ArcForge copy, or any other process, is refused.
//! The token also names the process instance, so a sender that exited and
//! left its pid to another process does not pass.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSBundle, NSData, NSDictionary, NSString, NSURL};

type OSStatus = i32;
type SecCSFlags = u32;

/// `errSecSuccess`.
const SUCCESS: OSStatus = 0;
/// `kSecCSDefaultFlags`.
const DEFAULT_FLAGS: SecCSFlags = 0;
/// `kSecCSSigningInformation`: the signing identity, team and hashes.
const SIGNING_INFORMATION: SecCSFlags = 1 << 1;
/// The size of an `audit_token_t`: eight 32-bit values.
const AUDIT_TOKEN_SIZE: usize = 32;

/// The extension's bundle identifier and place in ArcForge.app.
const EXTENSION_ID: &str = "com.stokaro.arcforge.quicklook";
const EXTENSION_BUNDLE: &str = "Contents/PlugIns/ArcForgeQuickLook.appex";

// The CF types are toll-free bridged: CFString with NSString, CFData with
// NSData, CFDictionary with NSDictionary and CFURL with NSURL.
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributeAudit: &'static NSString;
    static kSecCodeInfoIdentifier: &'static NSString;
    static kSecCodeInfoTeamIdentifier: &'static NSString;
    static kSecCodeInfoUnique: &'static NSString;

    fn SecCodeCopySelf(flags: SecCSFlags, code: *mut *const c_void) -> OSStatus;
    fn SecCodeCopyGuestWithAttributes(
        host: *const c_void,
        attributes: *const c_void,
        flags: SecCSFlags,
        guest: *mut *const c_void,
    ) -> OSStatus;
    fn SecCodeCheckValidity(
        code: *const c_void,
        flags: SecCSFlags,
        requirement: *const c_void,
    ) -> OSStatus;
    fn SecCodeCopyStaticCode(
        code: *const c_void,
        flags: SecCSFlags,
        static_code: *mut *const c_void,
    ) -> OSStatus;
    fn SecCodeCopyPath(
        static_code: *const c_void,
        flags: SecCSFlags,
        path: *mut *const c_void,
    ) -> OSStatus;
    fn SecCodeCopySigningInformation(
        code: *const c_void,
        flags: SecCSFlags,
        information: *mut *const c_void,
    ) -> OSStatus;
    fn SecStaticCodeCreateWithPath(
        path: *const c_void,
        flags: SecCSFlags,
        static_code: *mut *const c_void,
    ) -> OSStatus;
    fn SecRequirementCreateWithString(
        text: *const c_void,
        flags: SecCSFlags,
        requirement: *mut *const c_void,
    ) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

/// A Security object (`SecCodeRef`, `SecStaticCodeRef`, `SecRequirementRef`)
/// that a Copy or Create function returned: owned, released on drop.
struct Owned(NonNull<c_void>);

impl Owned {
    /// The object a call returned through `out`, if it succeeded.
    fn returned(status: OSStatus, out: *const c_void) -> Option<Self> {
        if status != SUCCESS {
            return None;
        }
        NonNull::new(out.cast_mut()).map(Self)
    }

    fn as_ptr(&self) -> *const c_void {
        self.0.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: The object came from a Copy or Create function, which
        // returns it retained; this is its one release.
        unsafe { CFRelease(self.0.as_ptr()) };
    }
}

/// A Core Foundation object returned retained through `out`, as the
/// toll-free bridged Foundation class `T`.
///
/// # Safety
/// `out` must be null or a retained object of a type bridged to `T`.
unsafe fn bridged<T: objc2::Message>(status: OSStatus, out: *const c_void) -> Option<Retained<T>> {
    if status != SUCCESS {
        return None;
    }
    // SAFETY: The caller guarantees the type; the Create rule transfers the
    // retain count to `Retained`.
    unsafe { Retained::from_raw(out.cast_mut().cast::<T>()) }
}

/// The signing facts of one code object.
#[derive(Debug, Default, Eq, PartialEq)]
struct Signing {
    identifier: Option<String>,
    team: Option<String>,
    /// The code directory hash.
    unique: Option<Vec<u8>>,
}

fn signing(code: &Owned) -> Option<Signing> {
    let mut information: *const c_void = ptr::null();
    // SAFETY: `code` is a valid code or static code object; the function
    // writes a retained CFDictionary to `information` on success.
    let status = unsafe {
        SecCodeCopySigningInformation(code.as_ptr(), SIGNING_INFORMATION, &mut information)
    };
    // SAFETY: A CFDictionary of CFString keys, bridged to NSDictionary.
    let information: Retained<NSDictionary<NSString, AnyObject>> =
        unsafe { bridged(status, information) }?;
    let value = |key: &NSString| information.objectForKey(key);
    let text = |key: &NSString| {
        value(key)
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string())
    };
    // SAFETY: The Security framework's constant keys.
    let (identifier, team, unique) = unsafe {
        (
            kSecCodeInfoIdentifier,
            kSecCodeInfoTeamIdentifier,
            kSecCodeInfoUnique,
        )
    };
    Some(Signing {
        identifier: text(identifier),
        team: text(team),
        unique: value(unique)
            .and_then(|value| value.downcast::<NSData>().ok())
            .map(|data| data.to_vec()),
    })
}

/// The requirement the sender's running code must satisfy: the extension's
/// identifier, and ArcForge's team behind an Apple-anchored certificate when
/// ArcForge has one.
fn requirement_text(team: Option<&str>) -> String {
    match team {
        Some(team) => format!(
            "identifier \"{EXTENSION_ID}\" and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
        ),
        None => format!("identifier \"{EXTENSION_ID}\""),
    }
}

/// A team identifier is ten upper-case letters and digits; anything else
/// would not belong in a requirement.
fn plain_team(team: &str) -> bool {
    !team.is_empty()
        && team
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

/// The extension inside the running application bundle, by its real path.
fn own_extension() -> Option<PathBuf> {
    let bundle = NSBundle::mainBundle().bundleURL().to_file_path()?;
    std::fs::canonicalize(bundle.join(EXTENSION_BUNDLE)).ok()
}

fn static_code(path: &Path) -> Option<Owned> {
    let url = NSURL::from_file_path(path)?;
    let mut code: *const c_void = ptr::null();
    // SAFETY: An NSURL is a CFURL; the function writes a retained static
    // code to `code` on success.
    let status = unsafe {
        SecStaticCodeCreateWithPath(Retained::as_ptr(&url).cast(), DEFAULT_FLAGS, &mut code)
    };
    Owned::returned(status, code)
}

/// Whether `audit_token`, the bytes of an `audit_token_t`, names a running
/// process of this bundle's own Quick Look extension. Any failure on the way
/// refuses.
pub(super) fn is_own_extension(audit_token: &[u8]) -> bool {
    check(audit_token).is_some()
}

fn check(audit_token: &[u8]) -> Option<()> {
    if audit_token.len() != AUDIT_TOKEN_SIZE {
        return None;
    }
    let extension = own_extension()?;

    // The sender's running code.
    let token = NSData::with_bytes(audit_token);
    // SAFETY: The Security framework's constant key.
    let key = unsafe { kSecGuestAttributeAudit };
    let attributes =
        NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[token.as_ref() as &AnyObject]);
    let mut guest: *const c_void = ptr::null();
    // SAFETY: A null host asks the kernel for the process the audit token
    // names; the attributes are a CFDictionary of a CFString key and CFData;
    // the function writes a retained code object to `guest` on success.
    let status = unsafe {
        SecCodeCopyGuestWithAttributes(
            ptr::null(),
            Retained::as_ptr(&attributes).cast(),
            DEFAULT_FLAGS,
            &mut guest,
        )
    };
    let guest = Owned::returned(status, guest)?;

    // Its bundle is this bundle's extension.
    let mut basis: *const c_void = ptr::null();
    // SAFETY: `guest` is a code object; a retained static code is written
    // to `basis` on success.
    let status = unsafe { SecCodeCopyStaticCode(guest.as_ptr(), DEFAULT_FLAGS, &mut basis) };
    let basis = Owned::returned(status, basis)?;
    let mut path: *const c_void = ptr::null();
    // SAFETY: `basis` is a static code; a retained CFURL is written to
    // `path` on success.
    let status = unsafe { SecCodeCopyPath(basis.as_ptr(), DEFAULT_FLAGS, &mut path) };
    // SAFETY: A CFURL, bridged to NSURL.
    let path: Retained<NSURL> = unsafe { bridged(status, path) }?;
    if std::fs::canonicalize(path.to_file_path()?).ok()? != extension {
        return None;
    }

    // ArcForge's own signing identity.
    let mut own: *const c_void = ptr::null();
    // SAFETY: A retained code object for this process is written to `own`.
    let status = unsafe { SecCodeCopySelf(DEFAULT_FLAGS, &mut own) };
    let own = signing(&Owned::returned(status, own)?)?;
    if own.team.as_deref().is_some_and(|team| !plain_team(team)) {
        return None;
    }

    // The running code is valid and meets the requirement.
    let text = NSString::from_str(&requirement_text(own.team.as_deref()));
    let mut requirement: *const c_void = ptr::null();
    // SAFETY: An NSString is a CFString; a retained requirement is written
    // to `requirement` on success.
    let status = unsafe {
        SecRequirementCreateWithString(
            Retained::as_ptr(&text).cast(),
            DEFAULT_FLAGS,
            &mut requirement,
        )
    };
    let requirement = Owned::returned(status, requirement)?;
    // SAFETY: Valid code and requirement objects.
    let status =
        unsafe { SecCodeCheckValidity(guest.as_ptr(), DEFAULT_FLAGS, requirement.as_ptr()) };
    if status != SUCCESS {
        return None;
    }

    // The same code as this bundle's extension, with ArcForge's team.
    let sender = signing(&guest)?;
    let installed = signing(&static_code(&extension)?)?;
    (sender.identifier.as_deref() == Some(EXTENSION_ID)
        && sender.unique.is_some()
        && sender.unique == installed.unique
        && sender.team == own.team)
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requirement_names_the_extension_and_the_team_when_there_is_one() {
        assert_eq!(
            requirement_text(None),
            "identifier \"com.stokaro.arcforge.quicklook\""
        );
        assert_eq!(
            requirement_text(Some("A1B2C3D4E5")),
            "identifier \"com.stokaro.arcforge.quicklook\" and anchor apple generic and certificate leaf[subject.OU] = \"A1B2C3D4E5\""
        );
        assert!(plain_team("A1B2C3D4E5"));
        assert!(!plain_team(""));
        assert!(!plain_team("A1B2\" or true"));
    }

    #[test]
    fn a_token_of_the_wrong_size_or_of_no_process_is_refused() {
        assert!(!is_own_extension(&[]));
        assert!(!is_own_extension(&[0; AUDIT_TOKEN_SIZE - 1]));
        // pid 0 with a zero pid version names no user process.
        assert!(!is_own_extension(&[0; AUDIT_TOKEN_SIZE]));
    }

    #[test]
    fn the_requirements_compile() {
        for team in [None, Some("A1B2C3D4E5")] {
            let text = NSString::from_str(&requirement_text(team));
            let mut requirement: *const c_void = ptr::null();
            // SAFETY: As in `check`.
            let status = unsafe {
                SecRequirementCreateWithString(
                    Retained::as_ptr(&text).cast(),
                    DEFAULT_FLAGS,
                    &mut requirement,
                )
            };
            assert!(Owned::returned(status, requirement).is_some(), "{team:?}");
        }
    }

    #[test]
    fn this_test_process_is_not_the_extension() {
        // A test binary has no extension in a bundle around it, and is not
        // the extension's code.
        assert!(own_extension().is_none());
        let mut own: *const c_void = ptr::null();
        // SAFETY: As in `check`.
        let status = unsafe { SecCodeCopySelf(DEFAULT_FLAGS, &mut own) };
        let own = Owned::returned(status, own).expect("own code");
        assert_ne!(
            signing(&own)
                .and_then(|signing| signing.identifier)
                .as_deref(),
            Some(EXTENSION_ID)
        );
    }
}
