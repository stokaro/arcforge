//! Items of a freedesktop Secret Service (GNOME Keyring, KWallet's Secret
//! Service, KeePassXC), for remembered archive passwords (#49). Compiled
//! into `arcforge-platform-fs`, the native layer the headless CLI may use;
//! see ../README.md.
//!
//! An item lives in the default collection with the attributes
//! `xdg:schema`, `service` and `account`, found by the last two. Locked
//! items and collections are unlocked through the service's own prompt,
//! which this module waits for. The secret travels over the user's session
//! bus in a `plain` session, which the specification allows: the bus is
//! local to the user's session, as the service itself is. It needs no
//! unsafe code.

use std::collections::HashMap;
use std::time::Duration;

use futures_lite::StreamExt;
use futures_lite::future;
use zbus::{Connection, DBusError, ObjectPath, OwnedObjectPath, OwnedVariant, Proxy, Variant};

const DESTINATION: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
/// The schema name libsecret and Seahorse show for an item.
const SCHEMA: &str = "org.stokaro.arcforge.ArchivePassword";
/// How long a call on the bus may take, prompts aside.
const TRANSPORT_LIMIT: Duration = Duration::from_secs(10);
/// How long the service's own unlock prompt may stay unanswered.
const PROMPT_LIMIT: Duration = Duration::from_secs(300);

/// Why a Secret Service call failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SecretServiceError {
    /// Locked, and the unlock prompt was dismissed or could not be shown.
    Locked,
    /// No session bus, no Secret Service on it, or no default collection.
    Unavailable(String),
    /// Another error from the bus or the service.
    Failed(String),
}

/// What a bus error means.
pub fn classify(error: &zbus::Error) -> SecretServiceError {
    match error {
        zbus::Error::MethodError(name, _, _) => classify_reply(name.as_str()),
        zbus::Error::FDO(error) => classify_reply(error.name().as_str()),
        zbus::Error::InputOutput(_)
        | zbus::Error::Address(_)
        | zbus::Error::Connection(..)
        | zbus::Error::Handshake(_) => {
            SecretServiceError::Unavailable(format!("no session bus: {error}"))
        }
        error => SecretServiceError::Failed(error.to_string()),
    }
}

fn classify_reply(name: &str) -> SecretServiceError {
    match name {
        "org.freedesktop.Secret.Error.IsLocked" => SecretServiceError::Locked,
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner"
        | "org.freedesktop.DBus.Error.Spawn.ServiceNotFound"
        | "org.freedesktop.DBus.Error.Spawn.ChildExited" => {
            SecretServiceError::Unavailable("no Secret Service runs on the session bus".into())
        }
        name => SecretServiceError::Failed(format!("the Secret Service answered {name}")),
    }
}

fn failed(error: zbus::Error) -> SecretServiceError {
    classify(&error)
}

/// The secret structure of the specification: session, parameters,
/// value and content type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

/// The items of one service in the default collection.
pub struct SecretService {
    service: String,
    label: String,
    /// The service may show its unlock prompt; tests turn it off.
    prompts: bool,
}

/// An open connection and `plain` session.
struct Session {
    connection: Connection,
    service: Proxy<'static>,
    path: OwnedObjectPath,
    prompts: bool,
}

impl Session {
    async fn open(prompts: bool) -> Result<Self, SecretServiceError> {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
            && std::env::var_os("XDG_RUNTIME_DIR").is_none()
        {
            return Err(SecretServiceError::Unavailable("no session bus".into()));
        }
        let connection = zbus::connection::Builder::session()
            .method_timeout(TRANSPORT_LIMIT)
            .build()
            .await
            .map_err(failed)?;
        let service = Proxy::new_owned(connection.clone(), DESTINATION, SERVICE_PATH, SERVICE)
            .await
            .map_err(failed)?;
        let (_, path): (OwnedVariant, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Variant::from("")))
            .await
            .map_err(failed)?;
        Ok(Self {
            connection,
            service,
            path,
            prompts,
        })
    }

    async fn proxy(
        &self,
        path: &ObjectPath<'_>,
        interface: &'static str,
    ) -> Result<Proxy<'static>, SecretServiceError> {
        Proxy::new_owned(
            self.connection.clone(),
            DESTINATION,
            path.to_owned(),
            interface,
        )
        .await
        .map_err(failed)
    }

    /// The unlocked and locked items with these attributes.
    async fn search(
        &self,
        attributes: &HashMap<&str, &str>,
    ) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>), SecretServiceError> {
        self.service
            .call("SearchItems", &(attributes,))
            .await
            .map_err(failed)
    }

    /// Unlock `objects`, through the service's prompt if it asks one.
    async fn unlock(&self, objects: &[OwnedObjectPath]) -> Result<(), SecretServiceError> {
        if objects.is_empty() {
            return Ok(());
        }
        if !self.prompts {
            return Err(SecretServiceError::Locked);
        }
        let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self
            .service
            .call("Unlock", &(objects,))
            .await
            .map_err(failed)?;
        if unlocked.len() == objects.len() {
            return Ok(());
        }
        if self.prompt(&prompt).await? {
            Ok(())
        } else {
            Err(SecretServiceError::Locked)
        }
    }

    /// Show a prompt the service returned and wait for its answer: whether
    /// it completed rather than being dismissed. `/` means no prompt.
    async fn prompt(&self, path: &OwnedObjectPath) -> Result<bool, SecretServiceError> {
        if path.as_str() == "/" {
            return Ok(true);
        }
        let prompt = self.proxy(path, PROMPT).await?;
        // Subscribed before the prompt is shown, so its answer is not lost.
        let mut completed = prompt.receive_signal("Completed").await.map_err(failed)?;
        prompt
            .call::<_, _, ()>("Prompt", &("",))
            .await
            .map_err(failed)?;
        let answer = async {
            match completed.next().await {
                Some(message) => {
                    let (dismissed, _): (bool, OwnedVariant) =
                        message.body().deserialize().map_err(failed)?;
                    Ok(!dismissed)
                }
                None => Err(SecretServiceError::Failed(
                    "the prompt ended without an answer".into(),
                )),
            }
        };
        future::or(answer, async {
            async_io::Timer::after(PROMPT_LIMIT).await;
            let _ = prompt.call::<_, _, ()>("Dismiss", &()).await;
            Ok(false)
        })
        .await
    }

    async fn close(self) {
        if let Ok(session) = self
            .proxy(&self.path.as_ref(), "org.freedesktop.Secret.Session")
            .await
        {
            let _ = session.call::<_, _, ()>("Close", &()).await;
        }
    }
}

impl SecretService {
    /// The items of `service`, created with `label` as their name.
    pub fn new(service: &str, label: &str) -> Self {
        Self {
            service: service.to_owned(),
            label: label.to_owned(),
            prompts: true,
        }
    }

    /// Fail with [`SecretServiceError::Locked`] where the service would
    /// ask the user to unlock, so a test never shows a dialog.
    pub fn without_prompts(mut self) -> Self {
        self.prompts = false;
        self
    }

    fn attributes<'a>(&'a self, account: Option<&'a str>) -> HashMap<&'a str, &'a str> {
        let mut attributes = HashMap::from([("service", self.service.as_str())]);
        if let Some(account) = account {
            attributes.insert("account", account);
        }
        attributes
    }

    fn run<T>(
        &self,
        work: impl AsyncFnOnce(&Session) -> Result<T, SecretServiceError>,
    ) -> Result<T, SecretServiceError> {
        async_io::block_on(async {
            let session = Session::open(self.prompts).await?;
            let result = work(&session).await;
            session.close().await;
            result
        })
    }

    /// The secret stored for `account`, or `None`.
    pub fn read(&self, account: &str) -> Result<Option<Vec<u8>>, SecretServiceError> {
        let attributes = self.attributes(Some(account));
        self.run(async |session| {
            let (unlocked, locked) = session.search(&attributes).await?;
            let item = match (unlocked.into_iter().next(), locked.into_iter().next()) {
                (Some(item), _) => item,
                (None, Some(item)) => {
                    session.unlock(std::slice::from_ref(&item)).await?;
                    item
                }
                (None, None) => return Ok(None),
            };
            let item = session.proxy(&item.as_ref(), ITEM).await?;
            let (_, _, value, _): Secret = item
                .call("GetSecret", &(&session.path,))
                .await
                .map_err(failed)?;
            Ok(Some(value))
        })
    }

    /// Store `secret` for `account` in the default collection, replacing
    /// an earlier one.
    pub fn write(&self, account: &str, secret: &[u8]) -> Result<(), SecretServiceError> {
        let mut attributes = self.attributes(Some(account));
        attributes.insert("xdg:schema", SCHEMA);
        self.run(async |session| {
            let (collection,): (OwnedObjectPath,) = session
                .service
                .call("ReadAlias", &("default",))
                .await
                .map_err(failed)?;
            if collection.as_str() == "/" {
                return Err(SecretServiceError::Unavailable(
                    "the Secret Service has no default collection".into(),
                ));
            }
            let proxy = session.proxy(&collection.as_ref(), COLLECTION).await?;
            if proxy.get_property::<bool>("Locked").await.map_err(failed)? {
                session.unlock(std::slice::from_ref(&collection)).await?;
            }
            let mut properties: HashMap<&str, Variant<'_>> = HashMap::new();
            properties.insert(
                "org.freedesktop.Secret.Item.Label",
                Variant::from(self.label.as_str()),
            );
            properties.insert(
                "org.freedesktop.Secret.Item.Attributes",
                Variant::from(attributes.clone()),
            );
            let secret: (ObjectPath<'_>, Vec<u8>, &[u8], &str) = (
                session.path.as_ref(),
                Vec::new(),
                secret,
                "text/plain; charset=utf8",
            );
            let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = proxy
                .call("CreateItem", &(properties, secret, true))
                .await
                .map_err(failed)?;
            if session.prompt(&prompt).await? {
                Ok(())
            } else {
                Err(SecretServiceError::Locked)
            }
        })
    }

    /// Remove the items for `account`; whether there was one.
    pub fn delete(&self, account: &str) -> Result<bool, SecretServiceError> {
        let attributes = self.attributes(Some(account));
        self.run(async |session| Ok(delete_found(session, &attributes).await? > 0))
    }

    /// Remove every item of the service; how many were removed.
    pub fn delete_all(&self) -> Result<usize, SecretServiceError> {
        let attributes = self.attributes(None);
        self.run(async |session| delete_found(session, &attributes).await)
    }
}

async fn delete_found(
    session: &Session,
    attributes: &HashMap<&str, &str>,
) -> Result<usize, SecretServiceError> {
    let (unlocked, locked) = session.search(attributes).await?;
    session.unlock(&locked).await?;
    let mut removed = 0;
    for item in unlocked.iter().chain(&locked) {
        let proxy = session.proxy(&item.as_ref(), ITEM).await?;
        let (prompt,): (OwnedObjectPath,) = proxy.call("Delete", &()).await.map_err(failed)?;
        if session.prompt(&prompt).await? {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the disposable Wayland session in check_linux_desktop_services.py"]
    fn desktop_session_round_trips_one_temporary_item() {
        assert_eq!(
            std::env::var("ARCFORGE_DISPOSABLE_SESSION").as_deref(),
            Ok("1")
        );
        let store =
            SecretService::new("org.stokaro.arcforge.test", "ArcForge test item").without_prompts();
        let account = format!("replay-{}", std::process::id());
        assert_eq!(store.read(&account), Ok(None));
        let sample = b"temporary test data";
        store.write(&account, sample).expect("write");
        let read = store.read(&account);
        assert_eq!(store.delete(&account), Ok(true));
        assert_eq!(read, Ok(Some(sample.to_vec())));
        assert_eq!(store.read(&account), Ok(None));
    }

    #[test]
    fn bus_errors_map_to_locked_unavailable_or_failed() {
        use zbus::Message;

        let call = Message::method_call("/", "Ping").build(&()).unwrap();
        let method = |name: &str| {
            let reply = Message::error(&call.header(), name)
                .build(&"test error")
                .unwrap();
            zbus::Error::from(reply)
        };
        assert_eq!(
            classify(&method("org.freedesktop.Secret.Error.IsLocked")),
            SecretServiceError::Locked
        );
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            "org.freedesktop.DBus.Error.Spawn.ServiceNotFound",
            "org.freedesktop.DBus.Error.Spawn.ChildExited",
        ] {
            assert!(
                matches!(classify(&method(name)), SecretServiceError::Unavailable(_)),
                "{name}"
            );
        }
        assert!(matches!(
            classify(&method("org.freedesktop.Secret.Error.NoSuchObject")),
            SecretServiceError::Failed(_)
        ));
    }
}
