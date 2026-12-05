//! Generic credentials in the Windows Credential Manager, for remembered
//! archive passwords (#49). Compiled into `arcforge-platform-fs`, the
//! native layer the headless CLI may use; see ../README.md.
//!
//! Each item is a `CRED_TYPE_GENERIC` credential whose target name is the
//! caller's service, a slash and an account name, persisted for this user
//! on this computer (`CRED_PERSIST_LOCAL_MACHINE`), so it does not roam
//! with a roaming profile. Windows protects the blob with the user's logon
//! credentials. The blob read back is zeroed before `CredFree` releases it.

use std::sync::atomic::{Ordering, compiler_fence};

use windows_sys::Win32::Foundation::{ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
    CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW,
};

/// Why a Credential Manager call failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CredentialError {
    /// No logon session holds credentials, as for some service accounts.
    Unavailable(String),
    /// Another error, with its Win32 code.
    Failed(String),
}

/// What a Win32 error other than `ERROR_NOT_FOUND` means.
pub fn classify(code: u32) -> CredentialError {
    if code == ERROR_NO_SUCH_LOGON_SESSION {
        CredentialError::Unavailable("this logon session has no credential store".into())
    } else {
        CredentialError::Failed(format!("Credential Manager answered error {code}"))
    }
}

/// `text` as NUL-terminated UTF-16.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The generic credentials of one service.
pub struct CredentialManager {
    service: String,
    label: String,
}

/// A credential Windows allocated, released once.
struct Allocated<T>(*mut T);

impl<T> Drop for Allocated<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: The pointer came from CredReadW or CredEnumerateW and
            // is freed once, here.
            unsafe { CredFree(self.0.cast()) };
        }
    }
}

impl CredentialManager {
    /// The credentials of `service`, created with `label` as their
    /// comment.
    pub fn new(service: &str, label: &str) -> Self {
        Self {
            service: service.to_owned(),
            label: label.to_owned(),
        }
    }

    fn target(&self, account: &str) -> Vec<u16> {
        wide(&format!("{}/{account}", self.service))
    }

    /// The secret stored for `account`, or `None`.
    pub fn read(&self, account: &str) -> Result<Option<Vec<u8>>, CredentialError> {
        let target = self.target(account);
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `target` is NUL-terminated and outlives the call;
        // `credential` receives a block that `Allocated` frees.
        let read = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if read == 0 {
            // SAFETY: Reads this thread's last error right after the call.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(classify(code))
            };
        }
        let credential = Allocated(credential);
        if credential.0.is_null() {
            return Err(CredentialError::Failed(
                "CredReadW returned no credential".into(),
            ));
        }
        // SAFETY: CredReadW succeeded, so the block holds a CREDENTIALW
        // whose blob pointer and size describe its secret.
        let (blob, size) = unsafe {
            (
                (*credential.0).CredentialBlob,
                (*credential.0).CredentialBlobSize,
            )
        };
        if blob.is_null() || size == 0 {
            return Ok(Some(Vec::new()));
        }
        let size = size as usize;
        // SAFETY: The blob holds `size` initialized bytes owned by the
        // block, which lives until `credential` drops.
        let secret = unsafe { std::slice::from_raw_parts(blob, size) }.to_vec();
        for offset in 0..size {
            // SAFETY: Each write stays inside the blob, which this process
            // owns until CredFree.
            unsafe { std::ptr::write_volatile(blob.add(offset), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        Ok(Some(secret))
    }

    /// Credential Manager never shows a prompt for these calls; this
    /// matches the other stores' interface.
    pub fn without_prompts(self) -> Self {
        self
    }

    /// Store `secret` for `account`, replacing an earlier one.
    pub fn write(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
        let size = u32::try_from(secret.len())
            .ok()
            .filter(|size| *size <= CRED_MAX_CREDENTIAL_BLOB_SIZE)
            .ok_or_else(|| {
                CredentialError::Failed(
                    "the password is longer than Credential Manager keeps".into(),
                )
            })?;
        let mut target = self.target(account);
        let mut comment = wide(&self.label);
        let mut user = wide("ArcForge");
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: comment.as_mut_ptr(),
            CredentialBlobSize: size,
            // CredWriteW reads the blob and does not write to it.
            CredentialBlob: secret.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: Every pointer in `credential` refers to a live buffer of
        // the stated size until the call returns; CredWriteW copies them.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            // SAFETY: Reads this thread's last error right after the call.
            return Err(classify(unsafe { GetLastError() }));
        }
        Ok(())
    }

    /// Remove the credential for `account`; whether there was one.
    pub fn delete(&self, account: &str) -> Result<bool, CredentialError> {
        self.delete_target(&self.target(account))
    }

    fn delete_target(&self, target: &[u16]) -> Result<bool, CredentialError> {
        // SAFETY: `target` is NUL-terminated and outlives the call.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
            return Ok(true);
        }
        // SAFETY: Reads this thread's last error right after the call.
        match unsafe { GetLastError() } {
            ERROR_NOT_FOUND => Ok(false),
            code => Err(classify(code)),
        }
    }

    /// Remove every credential of the service; how many were removed.
    pub fn delete_all(&self) -> Result<usize, CredentialError> {
        let filter = wide(&format!("{}/*", self.service));
        let mut count = 0_u32;
        let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `filter` is NUL-terminated; `count` and `list` receive
        // the number of credentials and an array that `Allocated` frees.
        if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut list) } == 0 {
            // SAFETY: Reads this thread's last error right after the call.
            return match unsafe { GetLastError() } {
                ERROR_NOT_FOUND => Ok(0),
                code => Err(classify(code)),
            };
        }
        let list = Allocated(list);
        let mut targets = Vec::new();
        for index in 0..count as usize {
            // SAFETY: The array holds `count` credential pointers, each to
            // a CREDENTIALW whose TargetName is NUL-terminated.
            let target = unsafe {
                let credential = *list.0.add(index);
                if credential.is_null() || (*credential).Type != CRED_TYPE_GENERIC {
                    continue;
                }
                let name = (*credential).TargetName;
                let mut length = 0;
                while *name.add(length) != 0 {
                    length += 1;
                }
                std::slice::from_raw_parts(name, length + 1).to_vec()
            };
            targets.push(target);
        }
        drop(list);
        let mut removed = 0;
        for target in targets {
            if self.delete_target(&target)? {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_logon_session_is_unavailable() {
        assert!(matches!(
            classify(ERROR_NO_SUCH_LOGON_SESSION),
            CredentialError::Unavailable(_)
        ));
        assert!(matches!(classify(5), CredentialError::Failed(reason) if reason.contains('5')));
    }
}
