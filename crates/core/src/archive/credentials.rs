//! Archive passwords remembered in the operating system's credential store
//! (#49), only when the user asks for it.
//!
//! ArcForge keeps no password file and no master password of its own. The
//! macOS Keychain, the Windows Credential Manager or a freedesktop Secret
//! Service holds a remembered password, and that store's own lock, unlock
//! and biometric prompts protect it. The core does not call those stores:
//! a platform adapter implements [`SecretStore`] with bytes in and out, and
//! [`RememberedPasswords`] turns them into [`ArchivePassword`]s, so the
//! password's bytes stay inside the core and the adapter.
//!
//! An item is found by a [`CredentialKey`]: a SHA-256 digest of the
//! archive's canonical path, so the store, which other programs and its own
//! management window may list, never shows where the archive is. The
//! schema and its migration rule are in docs/architecture.md.
//!
//! A preset can also name a password that belongs to no archive (#48). Its
//! item is found by a random [`CredentialId`], which is all a preset holds.

use std::fmt;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::ArchivePassword;
use crate::{BuildVariant, EditionFeature};

/// The service, or target name prefix, ArcForge's items are stored under.
pub const SERVICE: &str = "org.stokaro.arcforge.archive-password";
/// The label a store shows for an item, the same for every archive.
pub const ITEM_LABEL: &str = "ArcForge archive password";

/// Which operating-system store an adapter uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreKind {
    /// The macOS login keychain.
    Keychain,
    /// The Windows Credential Manager, as generic credentials.
    CredentialManager,
    /// A freedesktop Secret Service, such as GNOME Keyring or KWallet.
    SecretService,
}

impl StoreKind {
    /// The store of the system ArcForge was built for.
    pub fn of_this_system() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Keychain)
        } else if cfg!(windows) {
            Some(Self::CredentialManager)
        } else if cfg!(target_os = "linux") {
            Some(Self::SecretService)
        } else {
            None
        }
    }

    /// The store's name in a sentence, as each platform writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keychain => "the keychain",
            Self::CredentialManager => "Credential Manager",
            Self::SecretService => "the keyring",
        }
    }

    /// The store's name at the start of a sentence.
    pub fn title(self) -> &'static str {
        match self {
            Self::Keychain => "The keychain",
            Self::CredentialManager => "Credential Manager",
            Self::SecretService => "The keyring",
        }
    }

    /// The label of the choice to remember a password, in each platform's
    /// wording: the Finder's Connect to Server sheet on macOS, sentence-case
    /// check boxes on Windows and GNOME.
    pub fn remember_label(self) -> &'static str {
        match self {
            Self::Keychain => "Remember this password in my keychain",
            Self::CredentialManager => "Remember in Credential Manager",
            Self::SecretService => "Remember password in the keyring",
        }
    }
}

/// Why a store did not do what was asked. No variant carries a password.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StoreError {
    /// The store is locked and was not unlocked: its unlock prompt was
    /// canceled or could not be shown.
    Locked,
    /// There is no store to use: no keychain, no logon session, or no
    /// session bus or Secret Service. The reason is for the log.
    Unavailable(String),
    /// The store refused for another reason, for the log.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locked => f.write_str("the credential store is locked"),
            Self::Unavailable(reason) => write!(f, "no credential store is available: {reason}"),
            Self::Failed(reason) => write!(f, "the credential store failed: {reason}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// A platform's credential store, holding one secret per account under
/// the adapter's service. Every call may block, on a disk, a bus or the
/// store's own unlock prompt, so callers run it off the UI thread.
pub trait SecretStore: Send + Sync {
    fn kind(&self) -> StoreKind;
    /// The secret stored for `account`, or `None`.
    fn read(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError>;
    /// Store `secret` for `account`, replacing an earlier one.
    fn write(&self, account: &str, secret: &[u8]) -> Result<(), StoreError>;
    /// Remove the secret for `account`; whether there was one.
    fn delete(&self, account: &str) -> Result<bool, StoreError>;
    /// Remove every secret of the adapter's service; how many there were.
    fn delete_all(&self) -> Result<usize, StoreError>;
}

/// The account an archive's password is stored under: `v1:` and the
/// lowercase hexadecimal SHA-256 of a fixed prefix and the canonical path.
#[derive(Clone, Eq, PartialEq)]
pub struct CredentialKey(String);

impl CredentialKey {
    /// The prefix hashed before the path, so the digest is not a plain
    /// hash of a path that another program might also store.
    const DOMAIN: &'static [u8] = b"ArcForge archive password v1\0";

    /// The key of the archive at `path`, from its canonical absolute path
    /// with links resolved. Blocking: it asks the file system.
    pub fn for_archive(path: &Path) -> io::Result<Self> {
        Ok(Self::of_canonical(&std::fs::canonicalize(path)?))
    }

    /// The key of a path already canonical.
    pub fn of_canonical(path: &Path) -> Self {
        let mut digest = Sha256::new();
        digest.update(Self::DOMAIN);
        digest.update(path_bytes(path));
        let mut account = String::with_capacity(3 + 64);
        account.push_str("v1:");
        for byte in digest.finalize() {
            account.push_str(&format!("{byte:02x}"));
        }
        Self(account)
    }

    /// The key of a password that belongs to no archive: one a preset
    /// names (#48).
    pub fn for_preset(id: &CredentialId) -> Self {
        Self(format!("preset:v1:{}", id.0))
    }

    /// The account name the store keeps.
    pub fn account(&self) -> &str {
        &self.0
    }
}

/// The name of a password in the store that a preset refers to: 128 random
/// bits, so it says nothing about the password or what it is for. The
/// password itself is only in the store.
#[derive(Clone, Eq, PartialEq)]
pub struct CredentialId(String);

impl CredentialId {
    /// A new name. It fails without the system's random numbers: a name
    /// that could be guessed would let another preset use the password.
    pub fn new() -> io::Result<Self> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self(
            random.iter().map(|byte| format!("{byte:02x}")).collect(),
        ))
    }

    /// Read the 32 lowercase hexadecimal digits of [`Self::as_str`].
    /// Anything else, such as a password someone wrote there, is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 32
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CredentialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CredentialId").field(&self.0).finish()
    }
}

impl fmt::Debug for CredentialKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CredentialKey").field(&self.0).finish()
    }
}

/// The path's bytes as the operating system has them: UTF-16 code units,
/// little-endian, on Windows, and the raw bytes elsewhere.
fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str()
            .encode_wide()
            .flat_map(u16::to_le_bytes)
            .collect()
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(any(unix, windows)))]
    {
        path.to_string_lossy().into_owned().into_bytes()
    }
}

/// Remembered archive passwords in one store.
#[derive(Clone)]
pub struct RememberedPasswords(Arc<dyn SecretStore>);

impl RememberedPasswords {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self(store)
    }

    pub fn kind(&self) -> StoreKind {
        self.0.kind()
    }

    /// The password remembered for `key`. A stored value that is not a
    /// password, empty or not UTF-8, counts as none.
    pub fn find(&self, key: &CredentialKey) -> Result<Option<ArchivePassword>, StoreError> {
        Ok(self
            .0
            .read(key.account())?
            .and_then(|mut bytes| ArchivePassword::from_utf8(std::mem::take(&mut *bytes)).ok()))
    }

    /// Remember `password` for `key`, replacing an earlier one.
    pub fn remember(
        &self,
        key: &CredentialKey,
        password: &ArchivePassword,
    ) -> Result<(), StoreError> {
        self.0.write(key.account(), password.expose())
    }

    /// Forget the password remembered for `key`; whether there was one.
    pub fn forget(&self, key: &CredentialKey) -> Result<bool, StoreError> {
        self.0.delete(key.account())
    }

    /// Forget every archive password ArcForge remembered; how many.
    pub fn forget_all(&self) -> Result<usize, StoreError> {
        self.0.delete_all()
    }
}

impl fmt::Debug for RememberedPasswords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RememberedPasswords")
            .field(&self.kind())
            .finish()
    }
}

/// The operating system's store for ArcForge's items: the login keychain
/// on macOS, Credential Manager on Windows, the Secret Service on Linux.
/// The native calls are in `arcforge-platform-fs`, as the filesystem's
/// are. `None` on a system without one; on Linux a missing Secret Service
/// shows only when a call answers [`StoreError::Unavailable`].
pub fn system_store() -> Option<RememberedPasswords> {
    if !BuildVariant::CURRENT.has(EditionFeature::Passwords) {
        return None;
    }
    system_store_for(SERVICE)
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn system_store_for(service: &str) -> Option<RememberedPasswords> {
    use arcforge_platform_fs::{NativeCredentials, NativeKind};
    let native = NativeCredentials::new(service, ITEM_LABEL)?;
    let kind = match native.kind() {
        NativeKind::Keychain => StoreKind::Keychain,
        NativeKind::CredentialManager => StoreKind::CredentialManager,
        NativeKind::SecretService => StoreKind::SecretService,
    };
    Some(RememberedPasswords::new(Arc::new(SystemStore {
        native,
        kind,
    })))
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn system_store_for(_service: &str) -> Option<RememberedPasswords> {
    None
}

/// [`SecretStore`] over `arcforge-platform-fs`.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
struct SystemStore {
    native: arcforge_platform_fs::NativeCredentials,
    kind: StoreKind,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl From<arcforge_platform_fs::StoreFailure> for StoreError {
    fn from(failure: arcforge_platform_fs::StoreFailure) -> Self {
        use arcforge_platform_fs::StoreFailure;
        match failure {
            StoreFailure::Locked => Self::Locked,
            StoreFailure::Unavailable(reason) => Self::Unavailable(reason),
            StoreFailure::Failed(reason) => Self::Failed(reason),
        }
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl SecretStore for SystemStore {
    fn kind(&self) -> StoreKind {
        self.kind
    }

    fn read(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError> {
        // The adapter's buffer moves into one that is zeroed when dropped.
        Ok(self.native.read(account)?.map(Zeroizing::new))
    }

    fn write(&self, account: &str, secret: &[u8]) -> Result<(), StoreError> {
        Ok(self.native.write(account, secret)?)
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        Ok(self.native.delete(account)?)
    }

    fn delete_all(&self) -> Result<usize, StoreError> {
        Ok(self.native.delete_all()?)
    }
}

/// What a [`MemoryStore`] answers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MemoryState {
    #[default]
    Unlocked,
    /// Every call fails with [`StoreError::Locked`], as a store whose
    /// unlock prompt the user canceled.
    Locked,
    /// Every call fails with [`StoreError::Unavailable`].
    Unavailable,
}

/// A store in this process's memory, for tests and the native capture
/// scenes, which must not touch the user's real store. It forgets
/// everything when dropped, and zeroes what it held.
pub struct MemoryStore {
    kind: StoreKind,
    inner: Mutex<MemoryInner>,
}

#[derive(Default)]
struct MemoryInner {
    state: MemoryState,
    items: Vec<(String, Zeroizing<Vec<u8>>)>,
    /// Every call, in order, as `read`, `write`, `delete` or `delete_all`
    /// and the account; never the secret.
    calls: Vec<String>,
}

impl MemoryStore {
    pub fn new(kind: StoreKind) -> Self {
        Self {
            kind,
            inner: Mutex::default(),
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, MemoryInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_state(&self, state: MemoryState) {
        self.inner().state = state;
    }

    /// The accounts with a secret, in the order they were stored.
    pub fn accounts(&self) -> Vec<String> {
        self.inner()
            .items
            .iter()
            .map(|(account, _)| account.clone())
            .collect()
    }

    /// The calls made so far.
    pub fn calls(&self) -> Vec<String> {
        self.inner().calls.clone()
    }

    /// Whether any stored secret contains `needle`, for sentinel checks.
    pub fn holds(&self, needle: &[u8]) -> bool {
        self.inner()
            .items
            .iter()
            .any(|(_, secret)| secret.windows(needle.len()).any(|window| window == needle))
    }

    fn begin(
        &self,
        call: &str,
        account: &str,
    ) -> Result<std::sync::MutexGuard<'_, MemoryInner>, StoreError> {
        let mut inner = self.inner();
        inner
            .calls
            .push(format!("{call} {account}").trim_end().to_owned());
        match inner.state {
            MemoryState::Unlocked => Ok(inner),
            MemoryState::Locked => Err(StoreError::Locked),
            MemoryState::Unavailable => Err(StoreError::Unavailable(
                "the test store is unavailable".into(),
            )),
        }
    }
}

impl SecretStore for MemoryStore {
    fn kind(&self) -> StoreKind {
        self.kind
    }

    fn read(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError> {
        let inner = self.begin("read", account)?;
        Ok(inner
            .items
            .iter()
            .find(|(stored, _)| stored == account)
            .map(|(_, secret)| secret.clone()))
    }

    fn write(&self, account: &str, secret: &[u8]) -> Result<(), StoreError> {
        let mut inner = self.begin("write", account)?;
        inner.items.retain(|(stored, _)| stored != account);
        inner
            .items
            .push((account.to_owned(), Zeroizing::new(secret.to_vec())));
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        let mut inner = self.begin("delete", account)?;
        let before = inner.items.len();
        inner.items.retain(|(stored, _)| stored != account);
        Ok(inner.items.len() != before)
    }

    fn delete_all(&self) -> Result<usize, StoreError> {
        let mut inner = self.begin("delete_all", "")?;
        Ok(std::mem::take(&mut inner.items).len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "sentinel-store-Пароль-81";

    fn password(text: &str) -> ArchivePassword {
        ArchivePassword::new(text.into()).unwrap()
    }

    #[test]
    fn a_key_hides_the_path_and_names_the_schema() {
        let path = Path::new("/Users/someone/Secret plans/locked.rar");
        let key = CredentialKey::of_canonical(path);
        let account = key.account();
        assert!(account.starts_with("v1:"), "{account}");
        assert_eq!(account.len(), 3 + 64);
        assert!(account[3..].bytes().all(|byte| byte.is_ascii_hexdigit()));
        for part in ["Users", "someone", "Secret", "locked", "rar"] {
            assert!(!account.contains(part), "{account}");
            assert!(!format!("{key:?}").contains(part));
        }
        // The same path gives the same key; another path another one.
        assert_eq!(CredentialKey::of_canonical(path), key);
        assert_ne!(
            CredentialKey::of_canonical(Path::new("/Users/someone/Secret plans/locked2.rar")),
            key
        );
    }

    #[test]
    fn a_presets_password_has_a_random_name_and_no_archives_key() {
        let id = CredentialId::new().unwrap();
        assert_ne!(CredentialId::new().unwrap(), id);
        assert_eq!(CredentialId::parse(id.as_str()).as_ref(), Some(&id));
        for text in ["", SENTINEL, &"A".repeat(32), &"a".repeat(33)] {
            assert_eq!(CredentialId::parse(text), None, "{text}");
        }
        let store = Arc::new(MemoryStore::new(StoreKind::Keychain));
        let remembered = RememberedPasswords::new(store.clone());
        let key = CredentialKey::for_preset(&id);
        remembered.remember(&key, &password(SENTINEL)).unwrap();
        assert_eq!(store.accounts(), [format!("preset:v1:{}", id.as_str())]);
        assert!(
            remembered
                .find(&key)
                .unwrap()
                .unwrap()
                .matches(SENTINEL.as_bytes())
        );
        // Forget All Remembered Passwords reaches it.
        assert_eq!(remembered.forget_all().unwrap(), 1);
    }

    #[test]
    fn a_key_follows_the_file_not_the_spelling_of_its_path() {
        let directory = tempfile_dir();
        let file = directory.join("locked.rar");
        std::fs::write(&file, b"Rar!").unwrap();
        let spelled = directory.join(".").join("locked.rar");
        assert_eq!(
            CredentialKey::for_archive(&file).unwrap(),
            CredentialKey::for_archive(&spelled).unwrap()
        );
        assert!(CredentialKey::for_archive(&directory.join("missing.rar")).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let mut random = [0_u8; 8];
        getrandom::fill(&mut random).unwrap();
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let directory = std::env::temp_dir().join(format!("arcforge-credentials-{name}"));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn remember_find_forget_and_forget_all() {
        let store = Arc::new(MemoryStore::new(StoreKind::Keychain));
        let remembered = RememberedPasswords::new(store.clone());
        let first = CredentialKey::of_canonical(Path::new("/a.rar"));
        let second = CredentialKey::of_canonical(Path::new("/b.rar"));
        assert!(remembered.find(&first).unwrap().is_none());

        remembered.remember(&first, &password(SENTINEL)).unwrap();
        remembered.remember(&second, &password("other")).unwrap();
        let found = remembered.find(&first).unwrap().expect("remembered");
        assert!(found.matches(SENTINEL.as_bytes()));
        // Remembering again replaces the password.
        remembered.remember(&first, &password("newer")).unwrap();
        assert!(remembered.find(&first).unwrap().unwrap().matches(b"newer"));
        assert_eq!(store.accounts().len(), 2);

        assert!(remembered.forget(&first).unwrap());
        assert!(!remembered.forget(&first).unwrap());
        assert!(remembered.find(&first).unwrap().is_none());
        assert_eq!(remembered.forget_all().unwrap(), 1);
        assert!(store.accounts().is_empty());
        // The log of calls names accounts, never a password.
        let calls = store.calls().join("\n");
        assert!(
            !calls.contains(SENTINEL) && !calls.contains("newer"),
            "{calls}"
        );
    }

    #[test]
    fn a_locked_or_missing_store_says_so_and_keeps_nothing() {
        let store = Arc::new(MemoryStore::new(StoreKind::SecretService));
        let remembered = RememberedPasswords::new(store.clone());
        let key = CredentialKey::of_canonical(Path::new("/a.rar"));
        remembered.remember(&key, &password(SENTINEL)).unwrap();

        store.set_state(MemoryState::Locked);
        assert_eq!(remembered.find(&key).unwrap_err(), StoreError::Locked);
        assert_eq!(
            remembered.remember(&key, &password("x")).unwrap_err(),
            StoreError::Locked
        );
        assert_eq!(remembered.forget(&key).unwrap_err(), StoreError::Locked);

        // Unlocked again, the item is still there.
        store.set_state(MemoryState::Unlocked);
        assert!(
            remembered
                .find(&key)
                .unwrap()
                .unwrap()
                .matches(SENTINEL.as_bytes())
        );

        store.set_state(MemoryState::Unavailable);
        let error = remembered.forget_all().unwrap_err();
        assert!(matches!(error, StoreError::Unavailable(_)));
        assert!(!error.to_string().contains(SENTINEL));
        assert!(!format!("{remembered:?}").contains(SENTINEL));
    }

    #[test]
    fn a_stored_value_that_is_not_a_password_counts_as_none() {
        let store = Arc::new(MemoryStore::new(StoreKind::CredentialManager));
        let remembered = RememberedPasswords::new(store.clone());
        let key = CredentialKey::of_canonical(Path::new("/a.rar"));
        store.write(key.account(), &[0xff, 0xfe]).unwrap();
        assert!(remembered.find(&key).unwrap().is_none());
        store.write(key.account(), b"").unwrap();
        assert!(remembered.find(&key).unwrap().is_none());
    }

    #[test]
    fn each_platform_names_its_store_in_the_remember_choice() {
        assert_eq!(
            StoreKind::Keychain.remember_label(),
            "Remember this password in my keychain"
        );
        assert!(
            StoreKind::CredentialManager
                .remember_label()
                .contains("Credential Manager")
        );
        assert!(
            StoreKind::SecretService
                .remember_label()
                .contains("keyring")
        );
    }
}
