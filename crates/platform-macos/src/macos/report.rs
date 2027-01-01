//! Text-only reports, Inspector checksums and deferred Hex copies.

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{MainThreadMarker, NSArray, NSString};

/// Publish one prepared text item and return AppKit's result to the caller.
pub fn copy_support_report(text: &str) -> bool {
    MainThreadMarker::new().is_some() && write_report(&NSPasteboard::generalPasteboard(), text)
}

fn write_report(board: &NSPasteboard, text: &str) -> bool {
    write_text(board, text, None) == Some(true)
}

/// Read only the pasteboard ownership count. No clipboard contents are needed.
pub fn pasteboard_revision() -> Option<isize> {
    MainThreadMarker::new().map(|_| NSPasteboard::generalPasteboard().changeCount())
}

/// Return None if another item has replaced the one seen at the start of the copy.
pub fn copy_hex_if_current(text: &str, revision: isize) -> Option<bool> {
    MainThreadMarker::new()?;
    write_text(&NSPasteboard::generalPasteboard(), text, Some(revision))
}

fn write_text(board: &NSPasteboard, text: &str, revision: Option<isize>) -> Option<bool> {
    if revision.is_some_and(|expected| board.changeCount() != expected) {
        return None;
    }
    let item = NSPasteboardItem::new();
    // SAFETY: AppKit exports the immutable string type for the process lifetime.
    let kind = unsafe { NSPasteboardTypeString };
    if text.is_empty() || !item.setString_forType(&NSString::from_str(text), kind) {
        return Some(false);
    }
    let value = ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item);
    let items = NSArray::from_retained_slice(&[value]);
    // Building the pasteboard item can take time for a large payload.
    // Check again immediately before taking ownership.
    if revision.is_some_and(|expected| board.changeCount() != expected) {
        return None;
    }
    board.clearContents();
    Some(board.writeObjects(&items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_hex_copy_cannot_replace_a_newer_pasteboard_item() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let revision = board.changeCount();
        assert!(write_report(&board, "Newer text"));
        let newer = board.changeCount();
        assert_ne!(revision, newer);
        assert_eq!(write_text(&board, "Old Hex", Some(revision)), None);
        assert_eq!(board.changeCount(), newer);
        // SAFETY: AppKit exports the immutable string type for the process lifetime.
        let kind = unsafe { NSPasteboardTypeString };
        assert_eq!(board.stringForType(kind).unwrap().to_string(), "Newer text");
        assert_eq!(write_text(&board, "New Hex", Some(newer)), Some(true));
        assert_eq!(board.stringForType(kind).unwrap().to_string(), "New Hex");
    }

    #[test]
    fn a_support_report_replaces_the_text_only_when_prepared() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        // SAFETY: AppKit exports this type for the process lifetime.
        let kind = unsafe { NSPasteboardTypeString };
        assert!(write_report(&board, "First"));
        assert!(!write_report(&board, ""));
        assert_eq!(board.stringForType(kind).unwrap().to_string(), "First");
        let report = "ArcForge\nQuick Look — enabled\n";
        assert!(write_report(&board, report));
        assert_eq!(board.stringForType(kind).unwrap().to_string(), report);
    }
}
