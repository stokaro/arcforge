//! Open in ArcForge: its two buttons and the hand-over to Launch Services.
//! The App Store variant is compiled without this file.

use block2::RcBlock;
use dispatch2::{DispatchQoS, GlobalQueueIdentifier};
use objc2_app_kit::{NSRunningApplication, NSWorkspaceOpenConfiguration};
use objc2_foundation::NSUnderlyingErrorKey;

use super::*;

/// One button shows at a time: under a message the application can act on,
/// or else in the bar.
pub(super) struct Buttons {
    under_message: Retained<NSButton>,
    in_bar: Retained<NSButton>,
}

impl Buttons {
    /// Add the buttons at the end of `message` and `bar`.
    pub(super) fn add(
        controller: &PreviewController,
        message: &NSStackView,
        bar: &NSStackView,
    ) -> Self {
        let button = || {
            // SAFETY: openInArcForge: is defined on the controller's class and
            // takes the button as sender; Views clears the target.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Open in ArcForge"),
                    Some(controller),
                    Some(sel!(openInArcForge:)),
                    controller.mtm(),
                )
            };
            enable_open(&button);
            button
        };
        let buttons = Self {
            under_message: button(),
            in_bar: button(),
        };
        buttons.under_message.setHidden(true);
        small(&buttons.in_bar);
        message.addArrangedSubview(&buttons.under_message);
        bar.addView_inGravity(&buttons.in_bar, NSStackViewGravity::Trailing);
        buttons
    }

    pub(super) fn show_under_message(&self, under_message: bool) {
        self.under_message.setHidden(!under_message);
        self.in_bar.setHidden(under_message);
    }

    /// Leave no target pointing at a controller that goes away.
    pub(super) fn detach(&self) {
        for button in [&self.under_message, &self.in_bar] {
            // SAFETY: Clearing a control's weak target is always allowed.
            unsafe { button.setTarget(None) };
        }
    }
}

impl PreviewController {
    pub(super) fn open_in_app(&self) {
        let Some(url) = self.ivars().url.borrow().clone() else {
            return;
        };
        let Some(file) = url.to_file_path() else {
            log("Open in ArcForge failed: the preview has no file path");
            self.report_open_failure("The preview has no file path.");
            return;
        };
        let controller = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());
        // Finding ArcForge.app reads the disk and the open goes to Launch
        // Services: neither runs on the main thread, so the panel never
        // waits for them.
        DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
            DispatchQoS::UserInitiated,
        ))
        .exec_async(move || hand_over(&file, controller));
    }

    fn report_open_failure(&self, reason: &str) {
        if let Some(views) = self.ivars().views.get() {
            views.summary.setStringValue(&NSString::from_str(&format!(
                "ArcForge couldn’t open the archive. {}",
                text::sentence(reason)
            )));
        }
    }
}

/// The domains and codes of `error` and the errors under it
/// (`NSUnderlyingErrorKey`), outermost first, as
/// "NSCocoaErrorDomain 256 < NSOSStatusErrorDomain -54". Never a
/// description or another user-info value, which may name the file.
fn error_chain(error: &NSError) -> String {
    let mut chain = vec![format!("{} {}", error.domain(), error.code())];
    // SAFETY: Foundation's constant user-info key.
    let key = unsafe { NSUnderlyingErrorKey };
    let mut next = error.userInfo().objectForKey(key);
    // A cycle would be a Foundation bug; eight levels are plenty.
    while let Some(underlying) = next
        .take()
        .and_then(|object| object.downcast::<NSError>().ok())
        && chain.len() < 8
    {
        chain.push(format!("{} {}", underlying.domain(), underlying.code()));
        next = underlying.userInfo().objectForKey(key);
    }
    chain.join(" < ")
}

/// Show `message` under the outline of the preview `controller` names, if
/// it is still open. Callable from any thread.
fn report_open_failure_later(
    controller: MainThreadBound<Weak<PreviewController>>,
    message: String,
) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new()
            && let Some(controller) = controller.get(mtm).load()
        {
            controller.report_open_failure(&message);
        }
    });
}

/// Open in ArcForge, off the main thread: ask Launch Services to open
/// `file` with the ArcForge.app around this extension.
fn hand_over(file: &std::path::Path, controller: MainThreadBound<Weak<PreviewController>>) {
    let fail = |line: &str, message: &str, controller| {
        log(line);
        report_open_failure_later(controller, message.to_owned());
    };
    let Some(app) = containing_app() else {
        return fail(
            "Open in ArcForge failed: the extension is not inside ArcForge.app",
            why_not_inside(NSBundle::mainBundle().bundleURL().to_file_path().as_deref()),
            controller,
        );
    };
    let Some(document) = NSURL::from_file_path(file) else {
        return fail(
            "Open in ArcForge failed: the preview has no file path",
            "The preview has no file path.",
            controller,
        );
    };
    let controller = std::sync::Mutex::new(Some(controller));
    let completion = RcBlock::new(
        move |_app: *mut NSRunningApplication, error: *mut NSError| {
            // SAFETY: NSWorkspace passes a valid NSError or null.
            let Some(error) = (unsafe { error.as_ref() }) else {
                log("handed the archive to ArcForge");
                return;
            };
            // The description may name the file; the log gets the
            // domains and codes only, the label the description.
            log(&format!("Open in ArcForge failed: {}", error_chain(error)));
            if let Some(controller) = controller.lock().ok().and_then(|mut slot| slot.take()) {
                report_open_failure_later(controller, error.localizedDescription().to_string());
            }
        },
    );
    // Launch Services opens the file with the ArcForge.app around this
    // extension, starting it or bringing it forward, as Open With in the
    // Finder does. Naming the application keeps the file from another copy
    // of ArcForge. The open event carries the user's access to the file, so
    // ArcForge reads it without asking for the folder it is in.
    //
    // The Quick Look extension sandbox denies every Launch Services open
    // (the `lsopen` operation, NSCocoaErrorDomain 256 over
    // NSOSStatusErrorDomain -54), and the host's NSExtensionContext refuses
    // `openURL:`. The entitlements' one temporary exception allows `lsopen`
    // (docs/decisions/native-preview-hosts.md). Launch Services lets a
    // sandboxed caller open a document only with an application that claims
    // its type (NSOSStatusErrorDomain -10820); ArcForge claims every type
    // this extension previews (#58). The extension shows a failure under
    // the outline, so Launch Services shows no alert of its own.
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setPromptsUserIfNeeded(false);
    NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(
        &NSArray::from_retained_slice(&[document]),
        &app,
        &configuration,
        Some(&completion),
    );
}

/// The bundle identifier of the one application Open in ArcForge opens.
const APP_IDENTIFIER: &str = "com.stokaro.arcforge";

/// The ArcForge.app around this extension: the button opens only the
/// application it ships in. A copy of the extension installed anywhere
/// else has none.
fn containing_app() -> Option<Retained<NSURL>> {
    let extension = NSBundle::mainBundle().bundleURL().to_file_path()?;
    let app = app_around(&extension)?;
    registered_as_arcforge(app)
        .then(|| NSURL::from_file_path(app))
        .flatten()
}

/// The application folder whose Contents/PlugIns holds `extension`.
fn app_around(extension: &std::path::Path) -> Option<&std::path::Path> {
    let plugins = extension.parent()?;
    let contents = plugins.parent()?;
    let app = contents.parent()?;
    (plugins.file_name()? == "PlugIns"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app")
        .then_some(app)
}

/// Why [`containing_app`] found no application for `extension`, and what the
/// user can do about it.
fn why_not_inside(extension: Option<&std::path::Path>) -> &'static str {
    // macOS starts a downloaded application from a random read-only folder
    // until the user moves it in Finder (App Translocation). The extension
    // then runs from there too, and Launch Services knows only the original.
    let temporary = extension.is_some_and(|extension| {
        app_around(extension).is_some()
            && extension
                .components()
                .any(|part| part.as_os_str() == "AppTranslocation")
    });
    if temporary {
        "macOS runs ArcForge from a temporary copy. In Finder, drag ArcForge to the Applications folder, and open it again."
    } else {
        "This Quick Look extension is not inside ArcForge.app."
    }
}

/// Whether Launch Services knows `app` as ArcForge. Launch Services read
/// the application's Info.plist when it registered it; a build that read
/// that file from the extension's sandbox opened nothing on a click in the
/// SIP-on test VMs.
fn registered_as_arcforge(app: &std::path::Path) -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    let identifier = NSString::from_str(APP_IDENTIFIER);
    // macOS 12 and later list every copy; macOS 11 names the one it prefers.
    let copies = if workspace.respondsToSelector(sel!(URLsForApplicationsWithBundleIdentifier:)) {
        workspace
            .URLsForApplicationsWithBundleIdentifier(&identifier)
            .to_vec()
    } else {
        workspace
            .URLForApplicationWithBundleIdentifier(&identifier)
            .into_iter()
            .collect()
    };
    copies
        .iter()
        .any(|copy| copy.to_file_path().as_deref() == Some(app))
}

/// Turn an Open in ArcForge button off, with the reason as its tooltip,
/// when this extension is not inside ArcForge.app.
fn enable_open(button: &NSButton) {
    let inside = containing_app().is_some();
    button.setEnabled(inside);
    if !inside {
        let extension = NSBundle::mainBundle().bundleURL().to_file_path();
        button.setToolTip(Some(&NSString::from_str(why_not_inside(
            extension.as_deref(),
        ))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_copy_of_the_app_says_what_to_do() {
        let extension = "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
        let why =
            |folder: &str| why_not_inside(Some(&std::path::Path::new(folder).join(extension)));
        let moved = why("/private/var/folders/6s/x/T/AppTranslocation/0A1B/d");
        assert!(
            moved.contains("drag ArcForge to the Applications folder"),
            "{moved}"
        );
        // The name alone, or a copy of the extension elsewhere, is not that.
        for other in [
            why("/Applications"),
            why("/Users/me/AppTranslocation notes"),
            why_not_inside(Some(std::path::Path::new(
                "/T/AppTranslocation/0A1B/d/ArcForgeQuickLook.appex",
            ))),
            why_not_inside(None),
        ] {
            assert_eq!(
                other,
                "This Quick Look extension is not inside ArcForge.app."
            );
        }
    }

    #[test]
    fn an_error_chain_is_domains_and_codes_without_values() {
        use objc2_foundation::{NSDictionary, NSLocalizedDescriptionKey};

        fn error(
            domain: &str,
            code: isize,
            info: Option<&NSDictionary<NSString, AnyObject>>,
        ) -> Retained<NSError> {
            // SAFETY: The dictionary's keys are user-info keys.
            unsafe {
                NSError::errorWithDomain_code_userInfo(&NSString::from_str(domain), code, info)
            }
        }
        let status = error("NSOSStatusErrorDomain", -54, None);
        let path = NSString::from_str("/Users/someone/secret.zip");
        // SAFETY: Foundation's constant user-info keys.
        let keys = unsafe { [NSUnderlyingErrorKey, NSLocalizedDescriptionKey] };
        let values: [&AnyObject; 2] = [&status, &path];
        let info = NSDictionary::from_slices(&keys, &values);
        let cocoa = error("NSCocoaErrorDomain", 256, Some(&info));
        assert_eq!(
            error_chain(&cocoa),
            "NSCocoaErrorDomain 256 < NSOSStatusErrorDomain -54"
        );
        assert_eq!(error_chain(&status), "NSOSStatusErrorDomain -54");
    }

    /// An extension folder at `extension` in an application folder `app`,
    /// in a temporary folder that Launch Services has never registered.
    fn unregistered(app: &str, extension: &str) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let extension = root.path().join(app).join(extension);
        std::fs::create_dir_all(&extension).unwrap();
        (root, extension)
    }

    #[test]
    fn the_button_names_the_app_whose_plugins_hold_the_extension() {
        let (root, extension) =
            unregistered("ArcForge.app", "Contents/PlugIns/ArcForgeQuickLook.appex");
        let app = root.path().join("ArcForge.app");
        assert_eq!(app_around(&extension), Some(app.as_path()));
    }

    #[test]
    fn a_misplaced_extension_or_an_unregistered_app_opens_nothing() {
        for (app, extension) in [
            (
                "ArcForge.app",
                "Contents/Library/QuickLook/ArcForgeQuickLook.appex",
            ),
            ("ArcForge.app", "Contents/Resources/ArcForgeQuickLook.appex"),
            ("ArcForge", "Contents/PlugIns/ArcForgeQuickLook.appex"),
        ] {
            let (_root, extension) = unregistered(app, extension);
            assert!(app_around(&extension).is_none(), "{app}/{extension:?}");
        }
        let (root, _) = unregistered("ArcForge.app", "Contents/PlugIns/ArcForgeQuickLook.appex");
        assert!(!registered_as_arcforge(&root.path().join("ArcForge.app")));
    }
}
