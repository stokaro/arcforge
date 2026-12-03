use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::{NSAlert, NSAlertStyle, NSButton, NSTextField, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::ShellTarget;

pub(super) struct OpenPathPrompt {
    pub alert: Retained<NSAlert>,
    field: Retained<NSTextField>,
    open: Retained<NSButton>,
}

impl OpenPathPrompt {
    pub fn new(target: &ShellTarget, draft: &str) -> Self {
        let mtm = target.mtm();
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str("Open Archive by Path"));
        let open = alert.addButtonWithTitle(&NSString::from_str("Open"));
        let cancel = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));

        let field = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            NSRect::new(NSPoint::ZERO, NSSize::new(360.0, 24.0)),
        );
        let label = NSString::from_str("Archive path");
        field.setUsesSingleLineMode(true);
        field.setMaximumNumberOfLines(1);
        if let Some(cell) = field.cell() {
            cell.setWraps(false);
            cell.setScrollable(true);
        }
        field.setStringValue(&NSString::from_str(draft));
        field.setPlaceholderString(Some(&label));
        // SAFETY: NSTextField supplies the NSAccessibility label setter.
        // The shell retains the text delegate until the sheet closes.
        unsafe {
            let _: () = msg_send![&*field, setAccessibilityLabel: &*label];
            field.setDelegate(Some(ProtocolObject::from_ref(target)));
        }
        alert.setAccessoryView(Some(&field));
        alert.layout();
        alert.window().setInitialFirstResponder(Some(&field));

        let prompt = Self { alert, field, open };
        prompt.update_open_button();
        prompt
    }

    pub fn draft(&self) -> String {
        self.field
            .currentEditor()
            .map_or_else(|| self.field.stringValue(), |editor| editor.string())
            .to_string()
    }

    pub fn update_open_button(&self) {
        self.open.setEnabled(!self.draft().is_empty());
    }

    pub fn window(&self) -> Retained<NSWindow> {
        self.alert.window()
    }
}
