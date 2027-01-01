//! A save panel that chooses the new file's type (#502): an NSSavePanel
//! sheet whose accessory view holds a Format label and pop-up button, as
//! Archive Utility's and Preview's do. Choosing a type changes the name's
//! suffix. See ../../README.md.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSMenuItem, NSModalResponse, NSModalResponseOK, NSPopUpButton, NSSavePanel,
    NSTextField, NSView, NSWindow,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::RawWindowHandle;

use super::extraction_form::accessibility_label;
use crate::{SavePanel, name_for_type};

/// The space between the label and the pop-up, and around the row.
const GAP: f64 = 8.0;
/// The height of the accessory row: a regular pop-up button with the
/// standard margin above and below it.
const ROW_HEIGHT: f64 = 42.0;

struct Format {
    panel: Weak<NSSavePanel>,
    /// Each type's suffix, by the pop-up item's tag.
    extensions: Vec<String>,
    /// The one input's name, which keeps its suffix before a stream's.
    input: Option<String>,
    /// The tag of the type the pop-up showed last.
    current: Cell<usize>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom
    // Drop. MainThreadOnly keeps AppKit state and callbacks on the main
    // thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Format]
    struct FormatTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for FormatTarget {}

    impl FormatTarget {
        // SAFETY: NSPopUpButton sends this action with itself as the sole
        // argument.
        #[unsafe(method(formatChanged:))]
        fn format_changed(&self, sender: &NSPopUpButton) {
            let state = self.ivars();
            let Some(panel) = state.panel.load() else {
                return;
            };
            let Ok(chosen) = usize::try_from(sender.selectedTag()) else {
                return;
            };
            let extensions: Vec<_> = state.extensions.iter().map(String::as_str).collect();
            let name = panel.nameFieldStringValue().to_string();
            let previous = state.current.replace(chosen);
            let renamed = name_for_type(
                &name,
                &extensions,
                state.input.as_deref(),
                previous,
                chosen,
            );
            if renamed != name {
                panel.setNameFieldStringValue(&NSString::from_str(&renamed));
            }
        }
    }
);

fn owner(parent: RawWindowHandle, mtm: MainThreadMarker) -> Result<Retained<NSWindow>, String> {
    let RawWindowHandle::AppKit(handle) = parent else {
        return Err("the save panel requires an AppKit window".into());
    };
    NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|window| super::window_owns_view(window, handle.ns_view.as_ptr().cast_const()))
        .ok_or_else(|| "could not find the archive window".into())
}

/// Ask where to put a verified copy. The writer still has to publish
/// without replacing a file, even if AppKit confirmed a replacement.
pub fn copy_panel(
    parent: RawWindowHandle,
    request: crate::CopyPanel<'_>,
    answer: impl FnOnce(Option<PathBuf>) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the save panel requires the main thread")?;
    let window = owner(parent, mtm)?;
    let kind = UTType::typeWithFilenameExtension(&NSString::from_str(request.extension))
        .ok_or("could not identify the type of the new file")?;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setTitle(Some(&NSString::from_str(request.title)));
    panel.setMessage(Some(&NSString::from_str(request.message)));
    panel.setPrompt(Some(&NSString::from_str(request.prompt)));
    panel.setAllowedContentTypes(&NSArray::from_retained_slice(&[kind]));
    panel.setAllowsOtherFileTypes(false);
    panel.setCanCreateDirectories(true);
    panel.setExtensionHidden(false);
    panel.setNameFieldStringValue(&NSString::from_str(request.name));
    if let Some(url) = request.directory.and_then(NSURL::from_directory_path) {
        panel.setDirectoryURL(Some(&url));
    }

    let answer = RefCell::new(Some(answer));
    let held = panel.clone();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        if let Some(answer) = answer.borrow_mut().take() {
            let path = (response == NSModalResponseOK)
                .then(|| held.URL().and_then(|url| url.to_file_path()))
                .flatten();
            answer(path);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &handler);
    Ok(())
}

/// Show `panel` as a sheet on the window that holds the `parent` view and
/// call `answer` once it ends: with the chosen path and the index of the
/// type in the Format pop-up, or None when canceled.
pub fn save_panel(
    parent: RawWindowHandle,
    request: SavePanel<'_>,
    answer: impl FnOnce(Option<(PathBuf, usize)>) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the save panel requires the main thread")?;
    if request.formats.is_empty() || request.selected >= request.formats.len() {
        return Err("the save panel has no type to select".into());
    }
    let window = owner(parent, mtm)?;

    let panel = NSSavePanel::savePanel(mtm);
    panel.setTitle(Some(&NSString::from_str(request.title)));
    panel.setNameFieldStringValue(&NSString::from_str(request.name));
    if let Some(url) = request.directory.and_then(NSURL::from_directory_path) {
        panel.setDirectoryURL(Some(&url));
    }
    panel.setCanCreateDirectories(true);
    // The pop-up sets the suffix; the panel enforces none, since no system
    // type names a compound suffix such as .tar.gz.
    panel.setAllowsOtherFileTypes(true);
    panel.setExtensionHidden(false);

    let popup = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
        false,
    );
    let menu = popup.menu().ok_or("the Format pop-up has no menu")?;
    for (index, format) in request.formats.iter().enumerate() {
        if format.separated {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        popup.addItemWithTitle(&NSString::from_str(&format!(
            "{} (.{})",
            format.name, format.extension
        )));
        if let Some(item) = popup.lastItem() {
            item.setTag(index as isize);
        }
    }
    popup.selectItemWithTag(request.selected as isize);
    popup.sizeToFit();
    let label = NSTextField::labelWithString(&NSString::from_str(request.label), mtm);
    label.sizeToFit();
    accessibility_label(&popup, request.label.trim_end_matches(':'));
    let (label_size, popup_size) = (label.frame().size, popup.frame().size);
    let width = GAP + label_size.width + GAP + popup_size.width + GAP;
    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, ROW_HEIGHT)),
    );
    // The label's text sits on the pop-up's baseline, both centered in the
    // row.
    label.setFrameOrigin(NSPoint::new(
        GAP,
        ((ROW_HEIGHT - label_size.height) / 2.0).round() - 1.0,
    ));
    popup.setFrameOrigin(NSPoint::new(
        GAP + label_size.width + GAP,
        ((ROW_HEIGHT - popup_size.height) / 2.0).round(),
    ));
    accessory.addSubview(&label);
    accessory.addSubview(&popup);
    panel.setAccessoryView(Some(&accessory));

    let target = FormatTarget::alloc(mtm).set_ivars(Format {
        panel: Weak::from_retained(&panel),
        extensions: request
            .formats
            .iter()
            .map(|format| format.extension.to_owned())
            .collect(),
        input: request.input.map(str::to_owned),
        current: Cell::new(request.selected),
    });
    // SAFETY: NSObject's designated initializer.
    let target: Retained<FormatTarget> = unsafe { msg_send![super(target), init] };
    let object: &AnyObject = target.as_ref();
    // SAFETY: A control does not retain its target; the completion handler
    // below keeps `target` until the panel has ended. The selector is this
    // class's one-argument action method.
    unsafe {
        popup.setTarget(Some(object));
        popup.setAction(Some(sel!(formatChanged:)));
    }

    let answer = RefCell::new(Some(answer));
    let held = panel.clone();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        // AppKit retains the block until the sheet ends; the target and
        // the pop-up live as long.
        let _target = &target;
        let Some(answer) = answer.borrow_mut().take() else {
            return;
        };
        if response != NSModalResponseOK {
            return answer(None);
        }
        let path = held.URL().and_then(|url| url.to_file_path());
        let chosen = held
            .accessoryView()
            .and_then(|view| format_popup(&view))
            .and_then(|popup| usize::try_from(popup.selectedTag()).ok());
        answer(path.zip(chosen));
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &handler);
    Ok(())
}

/// The Format pop-up in a save panel's accessory view.
fn format_popup(accessory: &NSView) -> Option<Retained<NSPopUpButton>> {
    accessory
        .subviews()
        .into_iter()
        .find_map(|view| view.downcast::<NSPopUpButton>().ok())
}

/// The titles of the Format pop-up's types, without its separators, and
/// the selected one, for the native capture's record of a save panel.
#[cfg(feature = "native-capture")]
pub(super) fn format_items(panel: &NSSavePanel) -> Option<(Vec<String>, String)> {
    let accessory = panel.accessoryView()?;
    let popup = format_popup(&accessory)?;
    let items = popup
        .itemArray()
        .into_iter()
        .filter(|item| !item.isSeparatorItem())
        .map(|item| item.title().to_string())
        .collect();
    Some((items, popup.titleOfSelectedItem()?.to_string()))
}
