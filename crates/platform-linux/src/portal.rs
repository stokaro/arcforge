//! Desktop appearance through the XDG Settings portal and the OpenURI
//! portal's application chooser.

use futures_lite::StreamExt;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, Proxy};

use super::{AppearanceChange, ColorScheme};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
const COLOR_SCHEME: &str = "color-scheme";
const REDUCED_MOTION: &str = "reduced-motion";
const ENABLE_ANIMATIONS: &str = "enable-animations";

pub(super) async fn watch(changed: impl Fn(AppearanceChange)) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let proxy = Proxy::new(&connection, DESTINATION, PATH, INTERFACE).await?;
    // Subscribe before reading, so a change in between is not lost.
    let mut signals = proxy.receive_signal("SettingChanged").await?;
    let mut appearance = Appearance::default();
    for (namespace, key) in [
        (APPEARANCE, COLOR_SCHEME),
        (APPEARANCE, REDUCED_MOTION),
        (GNOME_INTERFACE, ENABLE_ANIMATIONS),
    ] {
        if let Some(value) = read(&proxy, namespace, key).await
            && let Some(change) = appearance.update(namespace, key, &value)
        {
            changed(change);
        }
    }
    while let Some(message) = signals.next().await {
        let Ok((namespace, key, value)) =
            message.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if let Some(change) = appearance.update(&namespace, &key, &value) {
            changed(change);
        }
    }
    Ok(())
}

/// `ReadOne` is in portal version 2. Version 1 has only `Read`, which wraps
/// the value in one more variant.
async fn read(proxy: &Proxy<'_>, namespace: &str, key: &str) -> Option<OwnedValue> {
    if let Ok(value) = proxy
        .call::<_, _, OwnedValue>("ReadOne", &(namespace, key))
        .await
    {
        return Some(value);
    }
    proxy.call("Read", &(namespace, key)).await.ok()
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

#[derive(Default)]
struct Appearance {
    reduced_motion: bool,
    animations_disabled: bool,
}

impl Appearance {
    fn update(
        &mut self,
        namespace: &str,
        key: &str,
        value: &Value<'_>,
    ) -> Option<AppearanceChange> {
        let mut value = value;
        while let Value::Value(inner) = value {
            value = inner;
        }
        match (namespace, key, value) {
            (APPEARANCE, COLOR_SCHEME, Value::U32(value)) => {
                return Some(AppearanceChange::ColorScheme(ColorScheme::from_portal(
                    *value,
                )));
            }
            (APPEARANCE, REDUCED_MOTION, Value::U32(value)) => self.reduced_motion = *value == 1,
            (GNOME_INTERFACE, ENABLE_ANIMATIONS, Value::Bool(value)) => {
                self.animations_disabled = !value;
            }
            _ => return None,
        }
        Some(AppearanceChange::ReduceMotion(
            self.reduced_motion || self.animations_disabled,
        ))
    }
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Value;

    use super::{
        APPEARANCE, Appearance, AppearanceChange, COLOR_SCHEME, ColorScheme, ENABLE_ANIMATIONS,
        GNOME_INTERFACE, REDUCED_MOTION,
    };

    #[test]
    fn both_portal_versions_give_the_scheme() {
        let mut appearance = Appearance::default();
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &Value::U32(1)),
            Some(AppearanceChange::ColorScheme(ColorScheme::PreferDark))
        );
        let wrapped = Value::Value(Box::new(Value::U32(2)));
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &wrapped),
            Some(AppearanceChange::ColorScheme(ColorScheme::PreferLight))
        );
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &Value::from("dark")),
            None
        );
    }

    #[test]
    fn either_desktop_preference_can_remove_pane_animation() {
        let mut appearance = Appearance::default();
        let reduces = Some(AppearanceChange::ReduceMotion(true));
        let animates = Some(AppearanceChange::ReduceMotion(false));
        let wrapped = Value::Value(Box::new(Value::U32(1)));
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &wrapped),
            reduces
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Value::Bool(true)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Value::U32(0)),
            animates
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Value::Bool(false)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Value::U32(7)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Value::Bool(false)),
            None
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Value::Bool(true)),
            animates
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, REDUCED_MOTION, &Value::U32(1)),
            None
        );
    }
}
