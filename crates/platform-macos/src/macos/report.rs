//! Text-only reports from Help. No archive transfer or promised data.

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{MainThreadMarker, NSArray, NSString};

/// Publish one prepared report and return AppKit's result to the caller.
pub fn copy_support_report(text: &str) -> bool {
    MainThreadMarker::new().is_some() && write_report(&NSPasteboard::generalPasteboard(), text)
}

fn write_report(board: &NSPasteboard, text: &str) -> bool {
    let item = NSPasteboardItem::new();
    // SAFETY: AppKit exports the immutable string type for the process lifetime.
    let kind = unsafe { NSPasteboardTypeString };
    if text.is_empty() || !item.setString_forType(&NSString::from_str(text), kind) {
        return false;
    }
    let value = ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item);
    let items = NSArray::from_retained_slice(&[value]);
    board.clearContents();
    board.writeObjects(&items)
}

#[cfg(test)]
mod tests {
    use super::*;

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
