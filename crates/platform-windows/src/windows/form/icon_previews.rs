//! Native samples for the File Explorer icon picker. Read the actual groups
//! from this executable, including before a change reaches the registry.

use std::cell::{Cell, RefCell};
use std::ptr::null;

use arcforge_form::ArchiveIconStyle;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CB_GETCURSEL, DestroyIcon, HICON, IMAGE_ICON, LoadImageW, STM_SETICON,
};

use super::SS_CENTERIMAGE;
use super::controls::{Builder, Control, STATIC};
use crate::archive_icons::preview_ids;

const SS_ICON: u32 = 3;
const SS_REALSIZECONTROL: u32 = 0x40;

struct Icon(HICON);

impl Icon {
    fn load(group: u16, side: i32) -> Option<Self> {
        // SAFETY: A null module name selects the process image. The low
        // word is a resource ID (MAKEINTRESOURCE), not a string address.
        // Without LR_SHARED we get the requested size and own the handle.
        let icon = unsafe {
            let module = GetModuleHandleW(null());
            if module.is_null() {
                return None;
            }
            LoadImageW(
                module,
                usize::from(group) as *const u16,
                IMAGE_ICON,
                side,
                side,
                0,
            )
        };
        if icon.is_null() {
            None
        } else {
            Some(Self(icon))
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: All three static controls have either received their
        // replacement handles or been destroyed with their page.
        unsafe { DestroyIcon(self.0) };
    }
}

struct Samples {
    style: ArchiveIconStyle,
    side: i32,
    icons: [Icon; 3],
}

impl Samples {
    fn load(style: ArchiveIconStyle, side: i32) -> Option<Self> {
        let [zip, seven, tar] = preview_ids(style);
        Some(Self {
            style,
            side,
            icons: [
                Icon::load(zip, side)?,
                Icon::load(seven, side)?,
                Icon::load(tar, side)?,
            ],
        })
    }
}

/// Decorative controls. The combo box remains the only tab stop and
/// announces the selected style even without icon resources.
pub(super) struct Previews {
    pub(super) slots: [Control; 3],
    choices: Cell<&'static [ArchiveIconStyle]>,
    side: Cell<i32>,
    shown: RefCell<Option<Samples>>,
}

impl Previews {
    pub(super) fn build(pane: &mut Builder) -> Self {
        let style = SS_ICON | SS_REALSIZECONTROL | SS_CENTERIMAGE;
        Self {
            slots: std::array::from_fn(|_| pane.add(STATIC, "", style, 0)),
            choices: Cell::new(&[]),
            side: Cell::new(0),
            shown: RefCell::default(),
        }
    }

    pub(super) fn sync(&self, list: Control, choices: &'static [ArchiveIconStyle]) -> bool {
        let before = self.choices.replace(choices);
        self.follow(list);
        before.is_empty() != choices.is_empty()
    }

    pub(super) fn size(&self, list: Control, available: i32) -> i32 {
        // SAFETY: The combo box is a child of this dialog on this thread.
        let dpi = unsafe { GetDpiForWindow(list.0) };
        let side = ((48 * dpi as i32 + 48) / 96).clamp(1, available.max(1));
        if self.side.replace(side) != side {
            self.follow(list);
        }
        side
    }

    /// The open list may highlight a choice the user has not committed.
    /// Always follow the control, including its reset on Escape.
    pub(super) fn follow(&self, list: Control) {
        let side = self.side.get();
        if side == 0 {
            return;
        }
        let style = usize::try_from(list.send(CB_GETCURSEL, 0, 0))
            .ok()
            .and_then(|index| self.choices.get().get(index).copied());
        if self.shown.borrow().as_ref().map(|s| (s.style, s.side)) == style.map(|s| (s, side)) {
            return;
        }
        let next = style.and_then(|style| Samples::load(style, side));
        for (index, slot) in self.slots.iter().enumerate() {
            let handle = next.as_ref().map_or(0, |set| set.icons[index].0 as usize);
            slot.send(STM_SETICON, handle, 0);
            slot.show(next.is_some());
        }
        self.shown.replace(next);
    }
}
