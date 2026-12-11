// ArcForge addition: the column of an outline.

use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id,
    mutability::InteriorMutable,
    rc::{Id, WeakId},
    runtime::{AnyObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityColumnRole, NSAccessibilityElement, NSAccessibilityRole,
};
use objc2_foundation::{NSCopying, NSInteger, NSObject, NSRect};

use crate::node::PlatformNode;

pub(crate) struct OutlineColumnIvars {
    outline: WeakId<PlatformNode>,
}

declare_class!(
    /// The one column of an outline whose rows have no cells. It covers the
    /// outline and has no name, because an application that uses AccessKit
    /// gives an outline no columns. VoiceOver enters an outline without a
    /// selected row only if the outline has a column or its rows have cells.
    #[derive(Debug)]
    pub(crate) struct OutlineColumn;

    unsafe impl ClassType for OutlineColumn {
        #[inherits(NSObject)]
        type Super = NSAccessibilityElement;
        type Mutability = InteriorMutable;
        const NAME: &'static str = "AccessKitOutlineColumn";
    }

    impl DeclaredClass for OutlineColumn {
        type Ivars = OutlineColumnIvars;
    }

    unsafe impl OutlineColumn {
        #[method_id(accessibilityRole)]
        fn role(&self) -> Id<NSAccessibilityRole> {
            unsafe { NSAccessibilityColumnRole }.copy()
        }

        #[method_id(accessibilityParent)]
        fn parent(&self) -> Option<Id<AnyObject>> {
            self.ivars()
                .outline
                .load()
                .map(|outline| Id::into_super(Id::into_super(Id::into_super(outline))))
        }

        #[method_id(accessibilityWindow)]
        fn window(&self) -> Option<Id<AnyObject>> {
            self.ivars()
                .outline
                .load()
                .and_then(|outline| unsafe { outline.accessibilityWindow() })
        }

        #[method_id(accessibilityTopLevelUIElement)]
        fn top_level(&self) -> Option<Id<AnyObject>> {
            self.ivars()
                .outline
                .load()
                .and_then(|outline| unsafe { outline.accessibilityTopLevelUIElement() })
        }

        #[method(accessibilityFrame)]
        fn frame(&self) -> NSRect {
            self.ivars()
                .outline
                .load()
                .map_or(NSRect::ZERO, |outline| unsafe { outline.accessibilityFrame() })
        }

        #[method(accessibilityIndex)]
        fn index(&self) -> NSInteger {
            0
        }

        #[method(isAccessibilityElement)]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[method(accessibilityNotifiesWhenDestroyed)]
        fn notifies_when_destroyed(&self) -> bool {
            true
        }

        #[method(isAccessibilitySelectorAllowed:)]
        fn is_selector_allowed(&self, selector: Sel) -> bool {
            selector == sel!(accessibilityRole)
                || selector == sel!(accessibilityRoleDescription)
                || selector == sel!(accessibilityParent)
                || selector == sel!(accessibilityWindow)
                || selector == sel!(accessibilityTopLevelUIElement)
                || selector == sel!(accessibilityFrame)
                || selector == sel!(accessibilityIndex)
                || selector == sel!(isAccessibilityElement)
                || selector == sel!(accessibilityNotifiesWhenDestroyed)
                || selector == sel!(isAccessibilitySelectorAllowed:)
        }
    }
);

impl OutlineColumn {
    pub(crate) fn new(outline: &PlatformNode) -> Id<Self> {
        let this = Self::alloc().set_ivars(OutlineColumnIvars {
            outline: WeakId::new(outline),
        });

        unsafe { msg_send_id![super(this), init] }
    }
}
