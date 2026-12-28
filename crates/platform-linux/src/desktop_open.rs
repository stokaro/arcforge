//! Finder delivers open requests to the running application on macOS. A
//! freedesktop file manager starts the desktop entry's executable instead.
//! Use a session-bus name to give that launch to the existing desktop.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use futures_channel::oneshot;
use futures_lite::future::{self, block_on};
use sha2::{Digest, Sha256};
use zbus::Proxy;
use zbus::connection::{self, Connection};
use zbus::fdo::{self, RequestNameFlags};

use super::reconnect::Pause;

const OBJECT: &str = "/com/stokaro/ArcForge/DesktopOpen";
const INTERFACE: &str = "com.stokaro.ArcForge.DesktopOpen1";
const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;
const MAX_ACTIVATION_BYTES: usize = 4096;
const PENDING_REQUESTS: usize = 16;

type Wake = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Intent {
    #[default]
    OpenArchives,
    Compress,
    Extract,
    Test,
    OpenAsFolder,
}

impl Intent {
    pub fn validate_count(self, count: usize) -> Result<(), &'static str> {
        match self {
            Self::Compress if count == 0 => Err("Select files or folders to compress"),
            Self::Extract | Self::Test | Self::OpenAsFolder if count != 1 => {
                Err("Select exactly one archive")
            }
            _ => Ok(()),
        }
    }

    fn action_method(self) -> Option<&'static str> {
        match self {
            Self::OpenArchives => None,
            Self::Compress => Some("Compress"),
            Self::Extract => Some("ExtractArchive"),
            Self::Test => Some("TestArchive"),
            Self::OpenAsFolder => Some("OpenAsFolder"),
        }
    }
}

pub struct Request {
    pub paths: Vec<PathBuf>,
    pub intent: Intent,
    pub startup_token: Option<String>,
}

/// Keep the session-bus name for the lifetime of the desktop window registry.
pub struct OpenRequests {
    /// Ends the listener when it is dropped.
    stop: Option<oneshot::Sender<()>>,
    listener: Option<JoinHandle<()>>,
    incoming: Receiver<Request>,
    wake: Wake,
}

impl Drop for OpenRequests {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

impl OpenRequests {
    /// Wake the desktop when requests arrive after the event loop starts.
    /// Requests received before startup are waiting for the first frame.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = Some(Arc::new(wake));
    }

    pub fn take(&self) -> impl Iterator<Item = Request> + '_ {
        self.incoming.try_iter().take(PENDING_REQUESTS)
    }
}

pub enum Launch {
    Primary(OpenRequests),
    Forwarded,
    BusUnavailable,
}

/// Listen in this process or deliver its arguments to the existing desktop.
/// A session without a bus can still launch normally. After discovering an
/// owner, return delivery errors to the caller so it cannot start a second
/// writer after an ambiguous acknowledgement.
pub fn listen_or_forward(
    profile: &Path,
    paths: &[PathBuf],
    intent: Intent,
) -> Result<Launch, String> {
    let session = connection::Builder::session;
    block_on(start(profile, paths, intent, session))
}

fn usable_startup_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= MAX_ACTIVATION_BYTES && !token.contains('\0')
}

/// A connection to the bus that `inbox` answers on.
async fn serve(connect: connection::Builder<'_>, inbox: &Inbox) -> zbus::Result<Connection> {
    connect
        .method_timeout(TIMEOUT)
        .serve_at(OBJECT, inbox.clone())
        .build()
        .await
}

/// Takes the name if no other process has it.
async fn claim(connection: &Connection, name: &str) -> zbus::Result<()> {
    let flags = RequestNameFlags::DO_NOT_QUEUE;
    connection.request_name_with_flags(name, flags).await?;
    Ok(())
}

/// Connects again each time the bus closed the connection. Without the name,
/// a file manager would start a second desktop on the same settings.
async fn keep_name(
    mut connection: Connection,
    name: String,
    inbox: Inbox,
    connect: impl Fn() -> connection::Builder<'static>,
) {
    let mut pause = Pause::default();
    let mut started = Instant::now();
    loop {
        connection.closed().await;
        connection = loop {
            pause.wait(started.elapsed()).await;
            started = Instant::now();
            // The bus may need some time to come back, and another desktop
            // may have the name until it quits.
            if let Ok(connection) = serve(connect(), &inbox).await
                && claim(&connection, &name).await.is_ok()
            {
                break connection;
            }
        };
    }
}

async fn start(
    profile: &Path,
    paths: &[PathBuf],
    intent: Intent,
    connect: impl Fn() -> connection::Builder<'static> + Send + 'static,
) -> Result<Launch, String> {
    let variable = |key| std::env::var_os(key).filter(|value| !value.is_empty());
    let session = if let Some(wayland) = variable("WAYLAND_DISPLAY") {
        // A Wayland socket can be named relative to the session runtime
        // directory or carry an absolute path of its own.
        let runtime = variable("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_default();
        Some(runtime.join(wayland).into_os_string())
    } else {
        variable("DISPLAY").or_else(|| variable("XDG_SESSION_ID"))
    };
    let name = desktop_name(profile, session.as_deref());
    let (send, incoming) = mpsc::sync_channel(PENDING_REQUESTS);
    let wake = Wake::default();
    let inbox = Inbox {
        send,
        wake: wake.clone(),
    };
    let connection = match serve(connect(), &inbox).await {
        Ok(connection) => connection,
        Err(_) => return Ok(Launch::BusUnavailable),
    };
    let is_first = || async {
        match claim(&connection, &name).await {
            Ok(()) => Ok(true),
            Err(zbus::Error::NameTaken) => Ok(false),
            Err(error) => Err(error.to_string()),
        }
    };
    if !is_first().await? {
        let paths = absolute_path_bytes(paths).map_err(|error| error.to_string())?;
        // Leave the environment alone on primary startup; winit consumes the
        // launcher's notification when it creates the initial window.
        let wayland = variable("WAYLAND_DISPLAY")
            .or_else(|| variable("WAYLAND_SOCKET"))
            .is_some();
        let token_name = if wayland {
            "XDG_ACTIVATION_TOKEN"
        } else {
            "DESKTOP_STARTUP_ID"
        };
        let token = std::env::var(token_name)
            .ok()
            .filter(|token| usable_startup_token(token));
        let forward = || async {
            let proxy = Proxy::new(&connection, name.as_str(), OBJECT, INTERFACE).await?;
            if let Some(method) = intent.action_method() {
                // An older owner may refuse this action. Opening these paths
                // as archives instead would perform a different operation.
                return proxy
                    .call(method, &(&paths, token.as_deref().unwrap_or("")))
                    .await;
            }
            if let Some(token) = &token {
                match proxy.call("OpenWithActivation", &(&paths, token)).await {
                    // This is a definitive refusal before queueing. It can
                    // happen when an older build is still running.
                    Err(error) if unknown_method(&error) => {}
                    result => return result,
                }
            }
            proxy.call("Open", &(&paths,)).await
        };
        let delivery_error = |error| {
            if intent.action_method().is_some() && unknown_method(&error) {
                "The running version of ArcForge does not accept this action. Quit ArcForge and choose the file manager action again.".into()
            } else {
                error.to_string()
            }
        };
        match forward().await {
            Ok(()) => return Ok(Launch::Forwarded),
            Err(error) if no_owner(&error) => {
                // The bus could not deliver to an owner. Start here if the
                // incumbent has quit, or give the request to its replacement.
                if !is_first().await? {
                    forward().await.map_err(delivery_error)?;
                    return Ok(Launch::Forwarded);
                }
            }
            Err(error) => return Err(delivery_error(error)),
        }
    }
    let (stop, stopped) = oneshot::channel::<()>();
    let listener = std::thread::Builder::new()
        .name("arcforge-desktop-open".into())
        .spawn(move || {
            let stopped = async {
                let _ = stopped.await;
            };
            let listening = keep_name(connection, name, inbox, connect);
            block_on(future::or(stopped, listening));
        })
        .map_err(|error| error.to_string())?;
    Ok(Launch::Primary(OpenRequests {
        stop: Some(stop),
        listener: Some(listener),
        incoming,
        wake,
    }))
}

fn unknown_method(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, ..) => {
            name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod"
        }
        zbus::Error::FDO(error) => matches!(error.as_ref(), fdo::Error::UnknownMethod(_)),
        _ => false,
    }
}

fn no_owner(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, ..) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.NameHasNoOwner"
                | "org.freedesktop.DBus.Error.ServiceUnknown"
        ),
        zbus::Error::FDO(error) => matches!(
            error.as_ref(),
            fdo::Error::NameHasNoOwner(_) | fdo::Error::ServiceUnknown(_)
        ),
        _ => false,
    }
}

fn desktop_name(profile: &Path, session: Option<&OsStr>) -> String {
    // The profile directory may be created after the desktop starts. Resolve
    // aliases in its existing parents so the bus name stays the same then.
    let canonical = profile.ancestors().find_map(|ancestor| {
        let resolved = ancestor.canonicalize().ok()?;
        let suffix = profile.strip_prefix(ancestor).ok()?;
        Some(if suffix.as_os_str().is_empty() {
            resolved
        } else {
            resolved.join(suffix)
        })
    });
    let profile = canonical.as_deref().unwrap_or(profile);
    let mut digest = Sha256::new();
    digest.update(profile.as_os_str().as_bytes());
    digest.update([0]);
    if let Some(session) = session {
        digest.update(session.as_bytes());
    }
    format!("com.stokaro.ArcForge.Desktop.p{:x}", digest.finalize())
}

fn absolute_path_bytes(paths: &[PathBuf]) -> std::io::Result<Vec<Vec<u8>>> {
    paths
        .iter()
        .map(|path| std::path::absolute(path).map(|path| path.into_os_string().into_vec()))
        .collect()
}

#[derive(Clone)]
struct Inbox {
    send: SyncSender<Request>,
    wake: Wake,
}

#[zbus::interface(name = "com.stokaro.ArcForge.DesktopOpen1")]
impl Inbox {
    fn open(&self, arguments: Vec<Vec<u8>>) -> fdo::Result<()> {
        self.enqueue(arguments, None, Intent::OpenArchives)
    }

    fn open_with_activation(&self, arguments: Vec<Vec<u8>>, token: String) -> fdo::Result<()> {
        if !usable_startup_token(&token) {
            return Err(fdo::Error::InvalidArgs("Invalid activation token".into()));
        }
        self.enqueue(arguments, Some(token), Intent::OpenArchives)
    }

    fn compress(&self, arguments: Vec<Vec<u8>>, token: String) -> fdo::Result<()> {
        self.file_action(Intent::Compress, arguments, token)
    }

    fn extract_archive(&self, arguments: Vec<Vec<u8>>, token: String) -> fdo::Result<()> {
        self.file_action(Intent::Extract, arguments, token)
    }

    fn test_archive(&self, arguments: Vec<Vec<u8>>, token: String) -> fdo::Result<()> {
        self.file_action(Intent::Test, arguments, token)
    }

    fn open_as_folder(&self, arguments: Vec<Vec<u8>>, token: String) -> fdo::Result<()> {
        self.file_action(Intent::OpenAsFolder, arguments, token)
    }
}

impl Inbox {
    fn file_action(
        &self,
        intent: Intent,
        arguments: Vec<Vec<u8>>,
        token: String,
    ) -> fdo::Result<()> {
        intent
            .validate_count(arguments.len())
            .map_err(|error| fdo::Error::InvalidArgs(error.into()))?;
        if !token.is_empty() && !usable_startup_token(&token) {
            return Err(fdo::Error::InvalidArgs("Invalid activation token".into()));
        }
        let token = (!token.is_empty()).then_some(token);
        self.enqueue(arguments, token, intent)
    }

    fn enqueue(
        &self,
        arguments: Vec<Vec<u8>>,
        startup_token: Option<String>,
        intent: Intent,
    ) -> fdo::Result<()> {
        let mut bytes_remaining = MAX_REQUEST_BYTES;
        let mut paths = Vec::new();
        for argument in arguments {
            if !argument.starts_with(b"/") || argument.contains(&0) {
                return Err(fdo::Error::InvalidArgs(
                    "Expected absolute file paths".into(),
                ));
            }
            bytes_remaining = bytes_remaining
                .checked_sub(argument.len().saturating_add(size_of::<PathBuf>()))
                .ok_or_else(|| {
                    fdo::Error::LimitsExceeded("The open request is too large".into())
                })?;
            paths.push(PathBuf::from(OsString::from_vec(argument)));
        }
        self.send
            .try_send(Request {
                paths,
                intent,
                startup_token,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => {
                    fdo::Error::LimitsExceeded("Too many pending open requests".into())
                }
                TrySendError::Disconnected(_) => fdo::Error::Failed("ArcForge is closing".into()),
            })?;
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use zbus::Message;
    use zbus::message::Type;

    use super::*;
    use crate::small_bus::{SmallBus, method};

    #[test]
    fn a_forwarded_request_keeps_non_utf8_paths_and_rejects_malformed_batches() {
        let (send, incoming) = mpsc::sync_channel(1);
        let inbox = Inbox {
            send,
            wake: Wake::default(),
        };
        let path = b"/folder/-workspace \xff.zip";
        assert!(
            inbox
                .open(vec![path.to_vec(), b"relative.zip".to_vec()])
                .is_err()
        );
        assert!(inbox.open(vec![b"/malformed\0.zip".to_vec()]).is_err());
        assert!(incoming.try_recv().is_err());
        inbox.open(vec![path.to_vec()]).unwrap();
        assert!(inbox.open(vec![path.to_vec()]).is_err());
        let request = incoming.try_recv().unwrap();
        assert_eq!(request.paths[0].as_os_str().as_bytes(), path);
        assert!(request.startup_token.is_none());
    }

    #[test]
    fn a_compression_request_carries_its_exact_selection_and_never_acts_as_open() {
        let (send, incoming) = mpsc::sync_channel(2);
        let inbox = Inbox {
            send,
            wake: Wake::default(),
        };
        let path = b"/folder/-selection \xff.txt";
        assert!(inbox.compress(Vec::new(), String::new()).is_err());
        assert!(
            inbox
                .compress(vec![b"/malformed\0.txt".to_vec()], String::new())
                .is_err()
        );
        assert!(
            inbox
                .compress(vec![path.to_vec()], "bad\0token".into())
                .is_err()
        );
        assert!(incoming.try_recv().is_err());
        inbox
            .compress(
                vec![path.to_vec(), b"/folder/selected directory".to_vec()],
                "activation".into(),
            )
            .unwrap();
        inbox.open(vec![b"/archive.zip".to_vec()]).unwrap();
        let compress = incoming.try_recv().unwrap();
        assert_eq!(compress.intent, Intent::Compress);
        assert_eq!(compress.paths[0].as_os_str().as_bytes(), path);
        assert_eq!(compress.paths[1], Path::new("/folder/selected directory"));
        assert_eq!(compress.startup_token.as_deref(), Some("activation"));
        assert_eq!(incoming.try_recv().unwrap().intent, Intent::OpenArchives);
    }

    #[test]
    fn archive_actions_require_one_path_and_keep_their_distinct_intents() {
        let (send, incoming) = mpsc::sync_channel(2);
        let inbox = Inbox {
            send,
            wake: Wake::default(),
        };
        let path = b"/folder/-Archive \xff.zip".to_vec();
        assert!(inbox.extract_archive(Vec::new(), String::new()).is_err());
        assert!(
            inbox
                .test_archive(vec![path.clone(), path.clone()], String::new())
                .is_err()
        );
        assert!(incoming.try_recv().is_err());

        inbox
            .extract_archive(vec![path.clone()], "extract".into())
            .unwrap();
        inbox
            .test_archive(vec![path.clone()], String::new())
            .unwrap();
        let extract = incoming.try_recv().unwrap();
        assert_eq!(extract.intent, Intent::Extract);
        assert_eq!(extract.paths[0].as_os_str().as_bytes(), path);
        assert_eq!(extract.startup_token.as_deref(), Some("extract"));
        let test = incoming.try_recv().unwrap();
        assert_eq!(test.intent, Intent::Test);
        assert_eq!(test.paths, extract.paths);
        assert!(test.startup_token.is_none());
        assert!(inbox.open_as_folder(vec![], String::new()).is_err());
        assert!(
            inbox
                .open_as_folder(vec![path.clone(), path.clone()], String::new())
                .is_err()
        );
        assert!(incoming.try_recv().is_err());
        inbox.open_as_folder(vec![path], "folder".into()).unwrap();
        let folder = incoming.try_recv().unwrap();
        assert_eq!(folder.intent, Intent::OpenAsFolder);
        assert_eq!(folder.intent.action_method(), Some("OpenAsFolder"));
        assert_eq!(folder.paths, extract.paths);
        assert_eq!(folder.startup_token.as_deref(), Some("folder"));
    }

    #[test]
    fn an_activation_token_is_queued_only_with_its_own_paths() {
        let (send, incoming) = mpsc::sync_channel(2);
        let inbox = Inbox {
            send,
            wake: Wake::default(),
        };
        assert!(
            inbox
                .open_with_activation(Vec::new(), "x".repeat(MAX_ACTIVATION_BYTES + 1))
                .is_err()
        );
        assert!(
            inbox
                .open_with_activation(Vec::new(), "bad\0token".into())
                .is_err()
        );
        inbox.open(vec![b"/first.zip".to_vec()]).unwrap();
        inbox
            .open_with_activation(vec![b"/second.zip".to_vec()], "  opaque token  ".into())
            .unwrap();
        let first = incoming.try_recv().unwrap();
        assert_eq!(first.paths, [PathBuf::from("/first.zip")]);
        assert!(first.startup_token.is_none());
        let second = incoming.try_recv().unwrap();
        assert_eq!(second.paths, [PathBuf::from("/second.zip")]);
        assert_eq!(second.startup_token.as_deref(), Some("  opaque token  "));
    }

    /// A bus closes its connections when it is started again.
    #[test]
    fn requests_arrive_again_after_the_bus_closed_the_connection() {
        let bus = SmallBus::new();
        let connect = bus.connect();
        let archives = ["/first.zip", "/second.zip"];
        let desktop = std::thread::spawn(move || {
            let profile = Path::new("/test/profile");
            let launch = block_on(start(profile, &[], Intent::OpenArchives, connect));
            let Ok(Launch::Primary(requests)) = launch else {
                panic!("the desktop did not get the name");
            };
            let wait = Duration::from_secs(60);
            archives.map(|_| requests.incoming.recv_timeout(wait).unwrap().paths)
        });
        for archive in archives {
            bus.accept().serve(|client, message| {
                if method(message).as_deref() == Some("RequestName") {
                    let call = Message::method_call(OBJECT, "Open").interface(INTERFACE);
                    let arguments = (vec![archive.as_bytes().to_vec()],);
                    client.send(&call.build(&arguments).unwrap());
                }
                // Its answer is the last message. The bus closes then.
                message.message_type() != Type::MethodReturn
            });
        }
        let opened = desktop.join().unwrap();
        assert_eq!(opened, archives.map(|archive| [PathBuf::from(archive)]));
    }

    #[test]
    fn desktop_names_are_scoped_to_the_session_and_settings_profile() {
        let name = |profile, session| desktop_name(Path::new(profile), Some(OsStr::new(session)));
        assert_ne!(name("/test/first", ":0"), name("/test/second", ":0"));
        assert_ne!(name("/test/first", ":0"), name("/test/first", ":1"));
    }

    #[test]
    fn profile_ownership_survives_creation_under_a_symlinked_parent() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let alias = scratch.path().join("alias");
        std::fs::create_dir(&home).unwrap();
        std::os::unix::fs::symlink(&home, &alias).unwrap();
        let expected = desktop_name(&home.join("settings"), None);
        assert_eq!(desktop_name(&alias.join("settings"), None), expected);
        std::fs::create_dir(home.join("settings")).unwrap();
        assert_eq!(desktop_name(&alias.join("settings"), None), expected);
    }
}
