//! Notifications through `UNUserNotificationCenter`, which knows an
//! application by its bundle. A program outside a bundle has none, and asking
//! for its center raises an exception, so every way in goes through
//! [`center`].

use std::ptr::NonNull;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSettings,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

/// How long macOS may take for what it does by itself.
const ANSWER: Duration = Duration::from_secs(10);
/// How often a wait looks whether it was stopped.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long the user has to answer whether ArcForge may show notifications.
/// The question stays in Notification Center after that.
const PERMISSION: Duration = Duration::from_secs(30);

const NO_BUNDLE: &str =
    "this ArcForge does not run from its application, which macOS needs for notifications";
/// `UNErrorCodeNotificationsNotAllowed`, whose own text does not say where to
/// allow them.
const NOT_ALLOWED: isize = 1;
const OFF: &str = "notifications of ArcForge are off in System Settings > Notifications";

define_class!(
    // SAFETY: NSObject has no subclass invariants, and this class has no
    // ivars and no Drop. Its only method reads nothing, so any thread may
    // call it.
    #[unsafe(super = NSObject)]
    #[name = "ArcForgeNotificationDelegate"]
    struct Presenter;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for Presenter {}

    // SAFETY: the method has the signature of the protocol and calls the
    // completion handler once, as the protocol asks.
    unsafe impl UNUserNotificationCenterDelegate for Presenter {
        /// macOS shows nothing while the application is in front, unless
        /// its delegate says otherwise.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            show: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            show.call((
                UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,
            ));
        }
    }
);

/// The notification center of this application, or why it has none.
fn center() -> Result<Retained<UNUserNotificationCenter>, String> {
    if crate::own_bundle().is_none() || NSBundle::mainBundle().bundleIdentifier().is_none() {
        return Err(NO_BUNDLE.into());
    }
    static PRESENTER: Once = Once::new();
    let center = UNUserNotificationCenter::currentNotificationCenter();
    PRESENTER.call_once(|| {
        // SAFETY: `init` of NSObject on a fresh allocation of this class.
        let presenter: Retained<Presenter> = unsafe { msg_send![Presenter::alloc(), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
        // The center holds its delegate weakly, and needs it as long as the
        // application runs.
        std::mem::forget(presenter);
    });
    Ok(center)
}

fn answer<T>(answers: &Receiver<T>, limit: Duration) -> Option<T> {
    answers.recv_timeout(limit).ok()
}

/// What `error` says, or `None` without one.
fn message(error: *mut NSError) -> Option<String> {
    // SAFETY: a completion handler gets null or an error that lives as long
    // as the call.
    let error = unsafe { error.as_ref() }?;
    if error.code() == NOT_ALLOWED && error.domain().to_string() == "UNErrorDomain" {
        return Some(OFF.into());
    }
    Some(error.localizedDescription().to_string())
}

fn status(center: &UNUserNotificationCenter) -> Option<UNAuthorizationStatus> {
    let (sender, answers) = channel();
    let handler = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the settings live as long as the call.
        let _ = sender.send(unsafe { settings.as_ref() }.authorizationStatus());
    });
    center.getNotificationSettingsWithCompletionHandler(&handler);
    answer(&answers, ANSWER)
}

/// Why ArcForge cannot show a notification, or `None` when it can or when
/// macOS will ask the user first. Once it has asked, macOS counts them as off
/// until the user allows them.
pub fn notifications_unavailable() -> Option<String> {
    autoreleasepool(|_| match center() {
        Err(reason) => Some(reason),
        Ok(center) => {
            (status(&center) == Some(UNAuthorizationStatus::Denied)).then(|| OFF.to_owned())
        }
    })
}

pub fn notify(title: &str, body: &str, stopped: &dyn Fn() -> bool) -> Result<(), String> {
    autoreleasepool(|_| {
        let center = center()?;
        match status(&center) {
            Some(UNAuthorizationStatus::Denied) => return Err(OFF.into()),
            Some(UNAuthorizationStatus::NotDetermined) => ask(&center, stopped)?,
            _ => {}
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        // A second notification with the same identifier would replace the
        // first.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let identifier = format!(
            "arcforge-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&identifier),
            &content,
            None,
        );
        let (sender, answers) = channel();
        let handler = RcBlock::new(move |error: *mut NSError| {
            let _ = sender.send(message(error));
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&handler));
        match answer(&answers, ANSWER) {
            Some(None) => Ok(()),
            Some(Some(reason)) => Err(reason),
            None => Err("macOS did not say whether it took the notification".into()),
        }
    })
}

/// Let macOS ask the user, once for each installation of ArcForge.
fn ask(center: &UNUserNotificationCenter, stopped: &dyn Fn() -> bool) -> Result<(), String> {
    type Granted = (bool, Option<String>);
    let (sender, answers): (Sender<Granted>, _) = channel();
    let handler = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        let _ = sender.send((granted.as_bool(), message(error)));
    });
    center
        .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &handler);
    let deadline = Instant::now() + PERMISSION;
    let answer = loop {
        match answers.recv_timeout(LOOK_EVERY) {
            Ok(answer) => break Some(answer),
            Err(_) if stopped() || Instant::now() >= deadline => break None,
            Err(_) => {}
        }
    };
    match answer {
        Some((true, _)) => Ok(()),
        Some((false, Some(reason))) => Err(reason),
        Some((false, None)) => Err(OFF.into()),
        None => Err(
            "macOS asks whether ArcForge may show notifications, and there is no answer yet".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `currentNotificationCenter` raises an exception there, which would end
    /// the process. A test binary is never in a bundle.
    #[test]
    fn outside_of_a_bundle_there_is_a_reason_and_no_exception() {
        assert!(crate::own_bundle().is_none());
        assert_eq!(notifications_unavailable().as_deref(), Some(NO_BUNDLE));
        assert_eq!(notify("Title", "Body", &|| false).unwrap_err(), NO_BUNDLE);
    }
}
