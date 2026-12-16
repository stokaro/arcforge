//! The open panel that asks the user to allow one file or folder, in an
//! edition in the App Sandbox (#634). See ../../README.md.

use std::cell::RefCell;
use std::path::PathBuf;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSOpenSavePanelDelegate,
};
use objc2_foundation::{
    MainThreadMarker, NSDictionary, NSError, NSLocalizedDescriptionKey, NSObject, NSObjectProtocol,
    NSString, NSURL, ns_string,
};
use raw_window_handle::RawWindowHandle;

use crate::{AccessPanel, is_hidden, permits_access_choice};

struct Question {
    path: PathBuf,
    exact_file: bool,
    /// What a wrong choice is told.
    correction: String,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom
    // Drop. MainThreadOnly keeps AppKit state and callbacks on the main
    // thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Question]
    struct AccessDelegate;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for AccessDelegate {}

    // SAFETY: The signatures are the protocol's.
    unsafe impl NSOpenSavePanelDelegate for AccessDelegate {
        #[unsafe(method(panel:shouldEnableURL:))]
        unsafe fn should_enable(&self, _panel: &AnyObject, url: &NSURL) -> bool {
            self.accepts(url)
        }

        #[unsafe(method(panel:validateURL:error:))]
        unsafe fn validate(
            &self,
            _panel: &AnyObject,
            url: &NSURL,
            error: *mut *mut NSError,
        ) -> bool {
            let accepted = self.accepts(url);
            if !accepted && !error.is_null() {
                // SAFETY: AppKit passes a place for an autoreleased error.
                unsafe { *error = Retained::autorelease_ptr(self.correction()) };
            }
            accepted
        }
    }
);

impl AccessDelegate {
    fn accepts(&self, url: &NSURL) -> bool {
        let question = self.ivars();
        url.to_file_path().is_some_and(|chosen| {
            permits_access_choice(&chosen, &question.path, question.exact_file)
        })
    }

    fn correction(&self) -> Retained<NSError> {
        let text = NSString::from_str(&self.ivars().correction);
        // SAFETY: The key is a constant of Foundation.
        let key = unsafe { NSLocalizedDescriptionKey };
        let info = NSDictionary::from_slices(&[key], &[&*text as &AnyObject]);
        // SAFETY: The dictionary has a string for the key, as Foundation
        // documents.
        unsafe {
            NSError::errorWithDomain_code_userInfo(ns_string!("ArcForgeAccess"), 1, Some(&info))
        }
    }
}

/// Show `request` as a sheet on the window that holds the `parent` view and
/// call `answer` once it ends: with what the user chose, which the process
/// may then use until it ends, or None when canceled.
pub fn ask_access(
    parent: RawWindowHandle,
    request: AccessPanel<'_>,
    answer: impl FnOnce(Option<PathBuf>) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the open panel requires the main thread")?;
    let RawWindowHandle::AppKit(handle) = parent else {
        return Err("the open panel requires an AppKit window".into());
    };
    let window = NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|window| super::window_owns_view(window, handle.ns_view.as_ptr().cast_const()))
        .ok_or("could not find the archive window")?;

    let panel = NSOpenPanel::openPanel(mtm);
    panel.setMessage(Some(&NSString::from_str(request.message)));
    panel.setPrompt(Some(&NSString::from_str(request.button)));
    panel.setCanChooseFiles(!request.folder);
    panel.setCanChooseDirectories(!request.exact_file);
    panel.setAllowsMultipleSelection(false);
    panel.setCanCreateDirectories(false);
    panel.setShowsHiddenFiles(is_hidden(request.path));
    // The panel opens in the folder it asks for, so its button allows that
    // folder without a selection. It selects a file it is given the URL of.
    let url = if request.folder {
        NSURL::from_directory_path(request.path)
    } else {
        NSURL::from_file_path(request.path)
    };
    if let Some(url) = url {
        panel.setDirectoryURL(Some(&url));
    }
    let delegate = AccessDelegate::alloc(mtm).set_ivars(Question {
        path: request.path.to_owned(),
        exact_file: request.exact_file,
        correction: request.correction.to_owned(),
    });
    // SAFETY: NSObject's designated initializer.
    let delegate: Retained<AccessDelegate> = unsafe { msg_send![super(delegate), init] };
    // SAFETY: The panel holds its delegate weakly; the completion handler
    // keeps it until the panel has ended.
    unsafe { panel.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };

    let answer = RefCell::new(Some(answer));
    let held = panel.clone();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let _delegate = &delegate;
        let Some(answer) = answer.borrow_mut().take() else {
            return;
        };
        let chosen = (response == NSModalResponseOK)
            .then(|| held.URL())
            .flatten()
            .and_then(|url| url.to_file_path());
        answer(chosen);
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &handler);
    Ok(())
}
