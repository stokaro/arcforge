//! The XDG Settings portal's `color-scheme`, read once and then watched,
//! and the OpenURI portal's application chooser.

use futures_lite::StreamExt;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, Proxy};

use super::ColorScheme;

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

pub(super) async fn watch(changed: impl Fn(ColorScheme)) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let proxy = Proxy::new(&connection, DESTINATION, PATH, INTERFACE).await?;
    // Subscribe before reading, so a change in between is not lost.
    let mut signals = proxy.receive_signal("SettingChanged").await?;
    if let Some(scheme) = read(&proxy).await {
        changed(scheme);
    }
    while let Some(message) = signals.next().await {
        let Ok((namespace, key, value)) =
            message.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if namespace == NAMESPACE
            && key == KEY
            && let Some(scheme) = scheme(&value)
        {
            changed(scheme);
        }
    }
    Ok(())
}

/// `ReadOne` is in portal version 2. Version 1 has only `Read`, which wraps
/// the value in one more variant.
async fn read(proxy: &Proxy<'_>) -> Option<ColorScheme> {
    if let Ok(value) = proxy
        .call::<_, _, OwnedValue>("ReadOne", &(NAMESPACE, KEY))
        .await
    {
        return scheme(&value);
    }
    let value: OwnedValue = proxy.call("Read", &(NAMESPACE, KEY)).await.ok()?;
    scheme(&value)
}

/// Ask the OpenURI portal to open `file`, letting the user choose the
/// application (`ask`). The portal answers with a request handle at once;
/// the chooser and the launch follow in the desktop's own process.
pub(super) async fn open_file(file: &std::fs::File, parent: &str) -> zbus::Result<()> {
    use std::collections::HashMap;
    let connection = Connection::session().await?;
    let proxy = Proxy::new(
        &connection,
        DESTINATION,
        PATH,
        "org.freedesktop.portal.OpenURI",
    )
    .await?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("ask", Value::from(true));
    options.insert("writable", Value::from(false));
    let _request: zbus::zvariant::OwnedObjectPath = proxy
        .call(
            "OpenFile",
            &(parent, zbus::zvariant::Fd::from(file), options),
        )
        .await?;
    Ok(())
}

/// Ask the file manager to show `uri` selected in its folder.
pub(super) async fn show_items(uri: &str) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let proxy = Proxy::new(
        &connection,
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .await?;
    proxy.call::<_, _, ()>("ShowItems", &(vec![uri], "")).await
}

fn scheme(value: &Value<'_>) -> Option<ColorScheme> {
    match value {
        Value::U32(value) => Some(ColorScheme::from_portal(*value)),
        Value::Value(inner) => scheme(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Value;

    use super::{ColorScheme, scheme};

    #[test]
    fn both_portal_versions_give_the_scheme() {
        assert_eq!(scheme(&Value::U32(1)), Some(ColorScheme::PreferDark));
        let wrapped = Value::Value(Box::new(Value::U32(2)));
        assert_eq!(scheme(&wrapped), Some(ColorScheme::PreferLight));
        assert_eq!(scheme(&Value::from("dark")), None);
    }
}
