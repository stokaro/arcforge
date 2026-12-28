//! One interface to the operating system's credential store: the login
//! keychain on macOS, Credential Manager on Windows and a Secret Service on
//! Linux. Each store's own module, in the platform crate's directory, makes
//! the native calls; this module only chooses one and names its errors. The
//! stores are part of the feature `password-store`.

/// Why a store did not do what was asked. No variant carries a secret.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StoreFailure {
    /// Locked, and its unlock prompt was canceled or could not be shown.
    Locked,
    /// There is no store to use; the reason is for the log.
    Unavailable(String),
    /// Another failure, for the log.
    Failed(String),
}

/// Which store [`NativeCredentials`] uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeKind {
    Keychain,
    CredentialManager,
    SecretService,
}

/// The secrets of one service in the operating system's store. Every call
/// may block on a disk, a bus or the store's unlock prompt.
#[cfg(all(
    feature = "password-store",
    any(target_os = "macos", windows, target_os = "linux")
))]
pub struct NativeCredentials {
    #[cfg(target_os = "macos")]
    store: super::macos_keychain::Keychain,
    #[cfg(windows)]
    store: super::windows_credentials::CredentialManager,
    #[cfg(target_os = "linux")]
    store: super::linux_secret_service::SecretService,
}

#[cfg(all(feature = "password-store", target_os = "macos"))]
impl From<super::macos_keychain::KeychainError> for StoreFailure {
    fn from(error: super::macos_keychain::KeychainError) -> Self {
        use super::macos_keychain::KeychainError;
        match error {
            KeychainError::Locked => Self::Locked,
            KeychainError::Unavailable(reason) => Self::Unavailable(reason),
            KeychainError::Failed(reason) => Self::Failed(reason),
        }
    }
}

#[cfg(all(feature = "password-store", windows))]
impl From<super::windows_credentials::CredentialError> for StoreFailure {
    fn from(error: super::windows_credentials::CredentialError) -> Self {
        use super::windows_credentials::CredentialError;
        match error {
            CredentialError::Unavailable(reason) => Self::Unavailable(reason),
            CredentialError::Failed(reason) => Self::Failed(reason),
        }
    }
}

#[cfg(all(feature = "password-store", target_os = "linux"))]
impl From<super::linux_secret_service::SecretServiceError> for StoreFailure {
    fn from(error: super::linux_secret_service::SecretServiceError) -> Self {
        use super::linux_secret_service::SecretServiceError;
        match error {
            SecretServiceError::Locked => Self::Locked,
            SecretServiceError::Unavailable(reason) => Self::Unavailable(reason),
            SecretServiceError::Failed(reason) => Self::Failed(reason),
        }
    }
}

#[cfg(all(
    feature = "password-store",
    any(target_os = "macos", windows, target_os = "linux")
))]
impl NativeCredentials {
    /// The items of `service`, created with `label` as their name. `None`
    /// on a system without a supported store.
    pub fn new(service: &str, label: &str) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let store = super::macos_keychain::Keychain::new(service, label);
        #[cfg(windows)]
        let store = super::windows_credentials::CredentialManager::new(service, label);
        #[cfg(target_os = "linux")]
        let store = super::linux_secret_service::SecretService::new(service, label);
        Some(Self { store })
    }

    /// Fail with [`StoreFailure::Locked`] where the store would ask the
    /// user to unlock it, so a test never shows a dialog.
    pub fn without_prompts(self) -> Self {
        Self {
            store: self.store.without_prompts(),
        }
    }

    pub fn kind(&self) -> NativeKind {
        #[cfg(target_os = "macos")]
        return NativeKind::Keychain;
        #[cfg(windows)]
        return NativeKind::CredentialManager;
        #[cfg(target_os = "linux")]
        return NativeKind::SecretService;
    }

    /// The secret stored for `account`, or `None`.
    pub fn read(&self, account: &str) -> Result<Option<Vec<u8>>, StoreFailure> {
        Ok(self.store.read(account)?)
    }

    /// Store `secret` for `account`, replacing an earlier one.
    pub fn write(&self, account: &str, secret: &[u8]) -> Result<(), StoreFailure> {
        Ok(self.store.write(account, secret)?)
    }

    /// Remove the secret for `account`; whether there was one.
    pub fn delete(&self, account: &str) -> Result<bool, StoreFailure> {
        Ok(self.store.delete(account)?)
    }

    /// Remove every secret of the service; how many there were.
    pub fn delete_all(&self) -> Result<usize, StoreFailure> {
        Ok(self.store.delete_all()?)
    }
}

/// No native credential store can be constructed on other systems, or without
/// the feature `password-store`.
#[cfg(not(all(
    feature = "password-store",
    any(target_os = "macos", windows, target_os = "linux")
)))]
pub enum NativeCredentials {}

#[cfg(all(
    test,
    not(all(
        feature = "password-store",
        any(target_os = "macos", windows, target_os = "linux")
    ))
))]
#[test]
fn no_native_store_is_advertised() {
    assert!(NativeCredentials::new("org.stokaro.arcforge.test", "Test").is_none());
}

#[cfg(not(all(
    feature = "password-store",
    any(target_os = "macos", windows, target_os = "linux")
)))]
impl NativeCredentials {
    /// No store in this build.
    pub fn new(_service: &str, _label: &str) -> Option<Self> {
        None
    }

    pub fn without_prompts(self) -> Self {
        match self {}
    }

    pub fn kind(&self) -> NativeKind {
        match *self {}
    }

    pub fn read(&self, _account: &str) -> Result<Option<Vec<u8>>, StoreFailure> {
        match *self {}
    }

    pub fn write(&self, _account: &str, _secret: &[u8]) -> Result<(), StoreFailure> {
        match *self {}
    }

    pub fn delete(&self, _account: &str) -> Result<bool, StoreFailure> {
        match *self {}
    }

    pub fn delete_all(&self) -> Result<usize, StoreFailure> {
        match *self {}
    }
}

#[cfg(all(
    test,
    feature = "password-store",
    any(target_os = "macos", windows, target_os = "linux")
))]
mod tests {
    use super::*;

    /// A service name of this test run only, never ArcForge's own.
    fn test_service() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        format!("org.stokaro.arcforge.test.{}.{nanos}", std::process::id())
    }

    /// Creates, reads, replaces and deletes items in the user's real store
    /// under a service name of its own. Where the system has no store, or
    /// it is locked and cannot ask, as on a CI runner without a Secret
    /// Service, the test says so and passes without checking anything
    /// more: a locked store must answer Locked at once, not ask. The probe
    /// writes, since a locked Secret Service collection can still be
    /// searched.
    #[test]
    fn the_native_store_creates_reads_replaces_and_deletes_an_item() {
        let service = test_service();
        let store = NativeCredentials::new(&service, "ArcForge test item")
            .unwrap()
            .without_prompts();
        match store.read("probe") {
            Ok(None) => {}
            Ok(Some(_)) => panic!("a fresh test service already holds an item"),
            Err(StoreFailure::Failed(reason)) => panic!("{reason}"),
            Err(failure) => {
                eprintln!("skipped: the credential store cannot be read: {failure:?}");
                return;
            }
        }
        match store
            .write("probe", b"probe")
            .and_then(|()| store.delete("probe"))
        {
            Ok(true) => {}
            Ok(false) => panic!("the probe was written but not found to delete"),
            Err(StoreFailure::Unavailable(reason)) => {
                eprintln!("skipped: no credential store: {reason}");
                return;
            }
            Err(StoreFailure::Locked) => {
                eprintln!("skipped: the credential store is locked and cannot ask");
                return;
            }
            Err(StoreFailure::Failed(reason)) => panic!("{reason}"),
        }
        let secret = "sentinel-native-Пароль-49".as_bytes();
        let result = (|| {
            store.write("first", secret)?;
            store.write("second", b"other")?;
            assert_eq!(store.read("first")?.as_deref(), Some(secret));
            store.write("first", b"replaced")?;
            assert_eq!(
                store.read("first")?.as_deref(),
                Some(b"replaced".as_slice())
            );
            assert!(store.delete("first")?);
            assert!(!store.delete("first")?);
            assert_eq!(store.read("first")?, None);
            store.write("third", b"more")?;
            assert_eq!(store.delete_all()?, 2);
            assert_eq!(store.read("second")?, None);
            Ok::<(), StoreFailure>(())
        })();
        // Whatever happened, nothing of this run stays behind.
        let _ = store.delete_all();
        result.unwrap();
    }
}
