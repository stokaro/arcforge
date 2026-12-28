//! Desktop appearance through the XDG Settings portal and the OpenURI
//! portal's application chooser.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::process::Command;
use std::time::Instant;

use futures_lite::{StreamExt, stream};
use zbus::connection::Builder;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedVariant, Proxy, Variant};

use super::reconnect::Pause;
use super::{AppearanceChange, ColorScheme};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
const COLOR_SCHEME: &str = "color-scheme";
const REDUCED_MOTION: &str = "reduced-motion";
const ENABLE_ANIMATIONS: &str = "enable-animations";
const KDE_ANIMATION_FACTOR: &str = "AnimationDurationFactor";

enum SettingsSignal {
    Portal(Message),
    KdeConfig(Message),
}

/// Reads the settings and tells of each change, for as long as the application
/// runs. Fails if there is no bus or no portal at the start. When the bus
/// closes the connection later, it connects again and reads all settings anew.
pub(super) async fn watch(
    connect: impl Fn() -> Builder<'static>,
    changed: impl Fn(AppearanceChange),
) -> zbus::Result<()> {
    let mut pause = Pause::default();
    let mut started = Instant::now();
    watch_until_closed(connect(), &changed).await?;
    loop {
        pause.wait(started.elapsed()).await;
        started = Instant::now();
        // The bus or the portal may need some time to come back.
        let _ = watch_until_closed(connect(), &changed).await;
    }
}

async fn watch_until_closed(
    connect: Builder<'static>,
    changed: impl Fn(AppearanceChange),
) -> zbus::Result<()> {
    let connection = connect.build().await?;
    let proxy = Proxy::new(&connection, DESTINATION, PATH, INTERFACE).await?;
    // Subscribe before reading, so a change in between is not lost.
    let signals = proxy.receive_signal("SettingChanged").await?;
    let mut appearance = Appearance {
        kde_session: in_kde_session(),
        ..Appearance::default()
    };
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
    // Older KDE portals do not publish reduced-motion, and their generic
    // settings can cache kdeglobals across KConfig notifications.
    let kde_signals = if appearance.portal_reduced_motion.is_none() && appearance.kde_session {
        let signals = watch_kde_config(&connection).await.ok();
        if let Some(disabled) = read_kde_motion() {
            appearance.kde_animations_disabled = Some(disabled);
            changed(appearance.motion());
        }
        signals
    } else {
        None
    };
    let mut signals = stream::iter(kde_signals)
        .flatten()
        .filter_map(Result::ok)
        .map(SettingsSignal::KdeConfig)
        .or(signals.map(SettingsSignal::Portal));
    while let Some(signal) = signals.next().await {
        let change = match signal {
            SettingsSignal::Portal(message) => {
                let Ok((namespace, key, value)) = message
                    .body()
                    .deserialize::<(String, String, OwnedVariant)>()
                else {
                    continue;
                };
                appearance.update(&namespace, &key, &value)
            }
            SettingsSignal::KdeConfig(message) => {
                if appearance.portal_reduced_motion.is_none()
                    && changes_kde_animation(&message)
                    && let Some(disabled) = read_kde_motion()
                {
                    appearance.kde_animations_disabled = Some(disabled);
                    Some(appearance.motion())
                } else {
                    None
                }
            }
        };
        if let Some(change) = change {
            changed(change);
        }
    }
    Ok(())
}

fn in_kde_session() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
}

async fn watch_kde_config(connection: &Connection) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .path("/kdeglobals")
        .interface("org.kde.kconfig.notify")
        .member("ConfigChanged")
        .build()?;
    MessageStream::for_match_rule(rule, connection, NonZeroUsize::new(16)).await
}

fn changes_kde_animation(message: &Message) -> bool {
    message
        .body()
        .deserialize::<HashMap<String, Vec<Vec<u8>>>>()
        .ok()
        .and_then(|mut groups| groups.remove("KDE"))
        .is_some_and(|keys| {
            keys.iter()
                .any(|key| key == KDE_ANIMATION_FACTOR.as_bytes())
        })
}

fn read_kde_motion() -> Option<bool> {
    ["kreadconfig6", "kreadconfig5"]
        .into_iter()
        .find_map(|tool| {
            let output = Command::new(tool)
                .args([
                    "--file",
                    "kdeglobals",
                    "--group",
                    "KDE",
                    "--key",
                    KDE_ANIMATION_FACTOR,
                    "--default",
                    "1",
                ])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let factor = std::str::from_utf8(&output.stdout)
                .ok()?
                .trim()
                .parse::<f64>()
                .ok()?;
            (factor.is_finite() && factor >= 0.0).then_some(factor == 0.0)
        })
}

/// `ReadOne` is in portal version 2. Version 1 has only `Read`, which wraps
/// the value in one more variant.
async fn read(proxy: &Proxy<'_>, namespace: &str, key: &str) -> Option<OwnedVariant> {
    if let Ok(value) = proxy
        .call::<_, _, OwnedVariant>("ReadOne", &(namespace, key))
        .await
    {
        return Some(value);
    }
    proxy.call("Read", &(namespace, key)).await.ok()
}

/// Subscribe before dispatch so an immediate terminal response cannot be
/// lost. Only transport calls are timed out. The user can take as long as
/// needed in a working chooser.
pub(super) async fn open_file(
    file: &std::fs::File,
    parent: &str,
    canceled: impl Fn() -> bool,
) -> zbus::Result<super::ApplicationChoice> {
    use std::{hash::BuildHasher, time::Duration};

    use futures_lite::future;

    use super::ApplicationChoice::{Canceled, Unconfirmed};

    const REQUEST: &str = "org.freedesktop.portal.Request";
    const REQUEST_ROOT: &str = "/org/freedesktop/portal/desktop/request";
    const TRANSPORT_LIMIT: Duration = Duration::from_secs(5);

    let connection = Builder::session()
        .method_timeout(TRANSPORT_LIMIT)
        .build()
        .await?;
    let portal = Proxy::new(
        &connection,
        DESTINATION,
        PATH,
        "org.freedesktop.portal.OpenURI",
    )
    .await?;
    let version = portal.get_property::<u32>("version").await?;
    if version < 3 {
        return Err(zbus::Error::Failure(format!(
            "The desktop application chooser needs OpenURI portal version 3 (found {version})."
        )));
    }
    let owner = zbus::fdo::DBusProxy::new(&connection)
        .await?
        .get_name_owner(DESTINATION.try_into()?)
        .await?;
    let portal = Proxy::new(
        &connection,
        owner.as_str(),
        PATH,
        "org.freedesktop.portal.OpenURI",
    )
    .await?;
    let sender = connection.unique_name().ok_or(zbus::Error::MissingField)?;
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(owner.as_str())
        .destination(sender.clone())
        .path_namespace(REQUEST_ROOT)
        .interface(REQUEST)
        .member("Response")
        .build()?;
    let mut replies =
        MessageStream::for_match_rule(rule, &connection, NonZeroUsize::new(16)).await?;
    if canceled() {
        return Ok(Canceled);
    }

    let nonce = std::hash::RandomState::new().hash_one(sender);
    let mut options = HashMap::new();
    options.insert("handle_token", Variant::from(format!("arcforge_{nonce:x}")));
    options.insert("ask", Variant::from(true));
    options.insert("writable", Variant::from(false));
    let handle: zbus::OwnedObjectPath = match portal
        .call("OpenFile", &(parent, zbus::Fd::from(file), options))
        .await
    {
        Ok(handle) => handle,
        Err(zbus::Error::MethodError(name, _, _))
            if matches!(
                name.as_str(),
                "org.freedesktop.portal.Error.Cancelled"
                    | "org.freedesktop.portal.Error.WindowDestroyed"
            ) =>
        {
            return Ok(Canceled);
        }
        Err(error)
            if matches!(&error, zbus::Error::MethodError(name, ..)
                if name.as_str().starts_with("org.freedesktop.portal.Error.")) =>
        {
            return Err(error);
        }
        // A transport failure does not establish whether the portal opened
        // the file. The temporary copy must remain available.
        Err(error) => return Ok(Unconfirmed(error.to_string())),
    };

    let response = async {
        while let Some(message) = replies.next().await {
            let message = message?;
            let header = message.header();
            if header
                .sender()
                .is_some_and(|sender| sender.as_str() == owner.as_str())
                && header
                    .path()
                    .is_some_and(|path| path.as_str() == handle.as_str())
            {
                let (code, _): (u32, HashMap<String, OwnedVariant>) =
                    message.body().deserialize()?;
                return Ok(code);
            }
        }
        Err(zbus::Error::InvalidReply)
    };
    let mut response = std::pin::pin!(response);
    let requested = async {
        while !canceled() {
            async_io::Timer::after(Duration::from_millis(40)).await;
        }
    };
    if let Some(result) = future::or(async { Some(response.as_mut().await) }, async {
        requested.await;
        None
    })
    .await
    {
        return open_file_response(result);
    }

    // Close guarantees there will be no Response. If Close loses the race,
    // a terminal response may already be queued. Give the reply priority.
    let close = async {
        let request = Proxy::new(&connection, owner.as_str(), handle.as_str(), REQUEST).await?;
        request.call::<_, _, ()>("Close", &()).await
    };
    let close = future::or(async { Ok(Some(response.as_mut().await)) }, async {
        close.await.map(|()| None)
    })
    .await;
    match close {
        Ok(Some(result)) => open_file_response(result),
        // The socket reader can have queued the response while Close was
        // being polled. Check once more before releasing the temporary copy.
        Ok(None) => match future::poll_once(response.as_mut()).await {
            Some(result) => open_file_response(result),
            None => Ok(Canceled),
        },
        Err(error) => {
            future::or(async { open_file_response(response.await) }, async {
                async_io::Timer::after(TRANSPORT_LIMIT).await;
                Ok(Unconfirmed(error.to_string()))
            })
            .await
        }
    }
}

fn open_file_response(response: zbus::Result<u32>) -> zbus::Result<super::ApplicationChoice> {
    use super::ApplicationChoice::{Canceled, Opened, Unconfirmed};

    match response {
        Ok(0) => Ok(Opened),
        Ok(1) => Ok(Canceled),
        Ok(_) => Err(zbus::Error::Failure(
            "The desktop application chooser did not open the file.".into(),
        )),
        Err(error) => Ok(Unconfirmed(error.to_string())),
    }
}

/// Ask the file manager to select a file or open a folder.
pub(super) async fn show(method: &'static str, uri: &str) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let proxy = Proxy::new(
        &connection,
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .await?;
    proxy.call::<_, _, ()>(method, &(vec![uri], "")).await
}

#[derive(Default)]
struct Appearance {
    portal_reduced_motion: Option<bool>,
    animations_disabled: bool,
    kde_animations_disabled: Option<bool>,
    kde_session: bool,
}

impl Appearance {
    fn motion(&self) -> AppearanceChange {
        // A mixed Plasma/GTK portal can publish both desktop settings. Honor
        // the Plasma preference when available, even when GTK reports disabled.
        let reduced = match self.portal_reduced_motion.or(self.kde_animations_disabled) {
            Some(disabled) => disabled || (!self.kde_session && self.animations_disabled),
            None => self.animations_disabled,
        };
        AppearanceChange::ReduceMotion(reduced)
    }

    fn update(
        &mut self,
        namespace: &str,
        key: &str,
        value: &Variant<'_>,
    ) -> Option<AppearanceChange> {
        let mut value = value;
        while let Variant::Variant(inner) = value {
            value = inner;
        }
        match (namespace, key, value) {
            (APPEARANCE, COLOR_SCHEME, Variant::U32(value)) => {
                return Some(AppearanceChange::ColorScheme(ColorScheme::from_portal(
                    *value,
                )));
            }
            (APPEARANCE, REDUCED_MOTION, Variant::U32(value)) => {
                self.portal_reduced_motion = Some(*value == 1);
            }
            (GNOME_INTERFACE, ENABLE_ANIMATIONS, Variant::Bool(value)) => {
                self.animations_disabled = !value;
            }
            _ => return None,
        }
        Some(self.motion())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::mpsc;

    use futures_lite::future;
    use zbus::{Message, Variant};

    use crate::small_bus::{SmallBus, method};

    use super::{
        APPEARANCE, Appearance, AppearanceChange, COLOR_SCHEME, ColorScheme, ENABLE_ANIMATIONS,
        GNOME_INTERFACE, KDE_ANIMATION_FACTOR, REDUCED_MOTION, changes_kde_animation, watch,
    };

    #[test]
    #[ignore = "requires the disposable Wayland session in check_linux_desktop_services.py"]
    fn desktop_session_reads_the_color_scheme_and_sends_a_notification() {
        assert_eq!(
            std::env::var("ARCFORGE_DISPOSABLE_SESSION").as_deref(),
            Ok("1")
        );
        async_io::block_on(async {
            let connection = super::Builder::session().build().await.unwrap();
            let proxy = super::Proxy::new(
                &connection,
                super::DESTINATION,
                super::PATH,
                super::INTERFACE,
            )
            .await
            .unwrap();
            let value = super::read(&proxy, APPEARANCE, COLOR_SCHEME)
                .await
                .expect("portal color scheme");
            assert!(matches!(
                Appearance::default().update(APPEARANCE, COLOR_SCHEME, &value),
                Some(AppearanceChange::ColorScheme(_))
            ));
        });
        assert_eq!(crate::notifications_unavailable(), None);
        crate::notify("ArcForge", "Desktop integration test").expect("notification reply");
    }

    /// The settings can have changed while there was no connection.
    #[test]
    fn the_appearance_is_read_again_after_the_bus_closed_the_connection() {
        let bus = SmallBus::new();
        let connect = bus.connect();
        let (send, changes) = mpsc::channel();
        let (stop, stopped) = futures_channel::oneshot::channel::<()>();
        let watcher = std::thread::spawn(move || {
            let watching = watch(connect, move |change| send.send(change).unwrap());
            let stopped = async { stopped.await.is_err() };
            // It ends by itself only if it fails.
            async_io::block_on(future::or(stopped, async { watching.await.is_ok() }))
        });
        for scheme in [1_u32, 2] {
            bus.accept().serve(|client, message| {
                if method(message).as_deref() != Some("ReadOne") {
                    return true;
                }
                let (_, key): (String, String) = message.body().deserialize().unwrap();
                let value = match key.as_str() {
                    COLOR_SCHEME => Variant::U32(scheme),
                    REDUCED_MOTION => Variant::U32(0),
                    _ => Variant::Bool(true),
                };
                let reply = Message::method_return(&message.header());
                client.send(&reply.build(&value).unwrap());
                // The last setting. The bus closes the connection here.
                key != ENABLE_ANIMATIONS
            });
        }
        let mut schemes = changes.iter().filter_map(|change| match change {
            AppearanceChange::ColorScheme(scheme) => Some(scheme),
            AppearanceChange::ReduceMotion(_) => None,
        });
        assert_eq!(schemes.next(), Some(ColorScheme::PreferDark));
        assert_eq!(schemes.next(), Some(ColorScheme::PreferLight));
        drop(stop);
        assert!(watcher.join().unwrap());
    }

    #[test]
    fn both_portal_versions_give_the_scheme() {
        let mut appearance = Appearance::default();
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &Variant::U32(1)),
            Some(AppearanceChange::ColorScheme(ColorScheme::PreferDark))
        );
        let wrapped = Variant::Variant(Box::new(Variant::U32(2)));
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &wrapped),
            Some(AppearanceChange::ColorScheme(ColorScheme::PreferLight))
        );
        assert_eq!(
            appearance.update(APPEARANCE, COLOR_SCHEME, &Variant::from("dark")),
            None
        );
    }

    #[test]
    fn either_desktop_preference_can_remove_pane_animation() {
        let mut appearance = Appearance::default();
        let reduces = Some(AppearanceChange::ReduceMotion(true));
        let animates = Some(AppearanceChange::ReduceMotion(false));
        let wrapped = Variant::Variant(Box::new(Variant::U32(1)));
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &wrapped),
            reduces
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Variant::Bool(true)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::U32(0)),
            animates
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Variant::Bool(false)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::U32(7)),
            reduces
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::Bool(false)),
            None
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Variant::Bool(true)),
            animates
        );
        assert_eq!(
            appearance.update(GNOME_INTERFACE, REDUCED_MOTION, &Variant::U32(1)),
            None
        );
    }

    #[test]
    fn legacy_kde_motion_stays_in_effect_until_the_portal_supplies_a_value() {
        let mut appearance = Appearance {
            kde_animations_disabled: Some(true),
            kde_session: true,
            ..Appearance::default()
        };
        assert_eq!(appearance.motion(), AppearanceChange::ReduceMotion(true));
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Variant::Bool(true)),
            Some(AppearanceChange::ReduceMotion(true))
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::U32(0)),
            Some(AppearanceChange::ReduceMotion(false))
        );
    }

    #[test]
    fn a_mixed_plasma_portal_uses_the_plasma_motion_preference() {
        let mut appearance = Appearance {
            kde_animations_disabled: Some(false),
            kde_session: true,
            ..Appearance::default()
        };
        assert_eq!(
            appearance.update(GNOME_INTERFACE, ENABLE_ANIMATIONS, &Variant::Bool(false)),
            Some(AppearanceChange::ReduceMotion(false))
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::U32(1)),
            Some(AppearanceChange::ReduceMotion(true))
        );
        assert_eq!(
            appearance.update(APPEARANCE, REDUCED_MOTION, &Variant::U32(0)),
            Some(AppearanceChange::ReduceMotion(false))
        );
    }

    #[test]
    fn only_a_kde_animation_change_requires_rereading_kdeglobals() {
        let message = |group, key: &str| {
            let changes = HashMap::from([(group, vec![key.as_bytes().to_vec()])]);
            Message::signal("/kdeglobals", "org.kde.kconfig.notify", "ConfigChanged")
                .build(&changes)
                .unwrap()
        };
        assert!(changes_kde_animation(&message("KDE", KDE_ANIMATION_FACTOR)));
        assert!(!changes_kde_animation(&message(
            "General",
            KDE_ANIMATION_FACTOR
        )));
        assert!(!changes_kde_animation(&message("KDE", "widgetStyle")));
    }
}
