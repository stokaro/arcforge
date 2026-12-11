//! Notifications through `org.freedesktop.Notifications`, which every
//! desktop's shell or notification daemon provides.

use std::collections::HashMap;
use std::time::Duration;

use zbus::fdo::DBusProxy;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The desktop file of ArcForge, whose name and icon the notification gets.
const DESKTOP_ENTRY: &str = "org.stokaro.arcforge";
/// A service that does not answer must not hold up the caller.
const ANSWER: Duration = Duration::from_secs(10);

/// Why a notification cannot be shown here, or `None` when it can. Blocks
/// until the session bus answers, so call it off the event loop.
pub fn notifications_unavailable() -> Option<String> {
    if !super::has_session_bus() {
        return Some("there is no desktop session here".into());
    }
    match async_io::block_on(has_service()) {
        Ok(true) => None,
        Ok(false) => Some("this desktop has no notification service".into()),
        Err(error) => Some(format!("the session bus did not answer: {error}")),
    }
}

/// Show a notification of ArcForge. Both texts are plain text. Blocks until
/// the notification service has it, so call it off the event loop.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    async_io::block_on(send(title, body))
        .map_err(|error| format!("the notification service did not take it: {error}"))
}

async fn connect() -> zbus::Result<Connection> {
    zbus::connection::Builder::session()?
        .method_timeout(ANSWER)
        .build()
        .await
}

/// Whether the service runs or the bus can start it.
async fn has_service() -> zbus::Result<bool> {
    let connection = connect().await?;
    let bus = DBusProxy::new(&connection).await?;
    if bus.name_has_owner(SERVICE.try_into()?).await? {
        return Ok(true);
    }
    let startable = bus.list_activatable_names().await?;
    Ok(startable.iter().any(|name| name.as_str() == SERVICE))
}

async fn send(title: &str, body: &str) -> zbus::Result<()> {
    let connection = connect().await?;
    let service = Proxy::new(&connection, SERVICE, PATH, SERVICE).await?;
    let abilities: Vec<String> = service.call("GetCapabilities", &()).await?;
    let body = if abilities.iter().any(|ability| ability == "body-markup") {
        as_markup(body)
    } else {
        body.to_owned()
    };
    let hints = HashMap::from([("desktop-entry", Value::from(DESKTOP_ENTRY))]);
    let no_actions: [&str; 0] = [];
    // Replaces no other one, and stays as long as the desktop decides.
    let (replaces, stays) = (0_u32, -1_i32);
    let _id: u32 = service
        .call(
            "Notify",
            &(
                "ArcForge",
                replaces,
                DESKTOP_ENTRY,
                title,
                body.as_str(),
                no_actions.as_slice(),
                hints,
                stays,
            ),
        )
        .await?;
    Ok(())
}

/// The body of a notification can have tags. A file name must not become
/// one.
fn as_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_is_no_tag() {
        assert_eq!(
            super::as_markup("“a <b> & c &amp;.zip” is ready."),
            "“a &lt;b&gt; &amp; c &amp;amp;.zip” is ready."
        );
    }
}
