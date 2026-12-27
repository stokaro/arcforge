//! What the list of pages and the tables share: the system's list view.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Controls::{
    HIMAGELIST, ILC_COLOR, ImageList_Create, ImageList_Destroy, ImageList_GetIconSize, LVCOLUMNW,
    LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_DELETEALLITEMS, LVM_GETIMAGELIST,
    LVM_GETITEMCOUNT, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETCOLUMNWIDTH,
    LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST, LVM_SETITEMSTATE, LVM_SETITEMTEXTW,
    LVNI_SELECTED, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_EX_LABELTIP, LVS_NOCOLUMNHEADER,
    LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, LVSIL_SMALL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, WS_EX_CLIENTEDGE, WS_GROUP,
    WS_TABSTOP,
};

use super::controls::{Builder, Control, LIST_VIEW, Ruler, wide};

/// A position or a count as the list wants it.
pub(super) fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// Make a list of rows, one of which can be selected. `style` and `extended`
/// go beyond what every list here has.
pub(super) fn add_list(parent: &mut Builder, name: &str, style: u32, extended: u32) -> Control {
    let list = parent.add(
        LIST_VIEW,
        name,
        WS_TABSTOP | WS_GROUP | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | style,
        WS_EX_CLIENTEDGE,
    );
    let extended = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP | extended;
    let mask = extended as usize;
    list.send(LVM_SETEXTENDEDLISTVIEWSTYLE, mask, extended as isize);
    list
}

impl Control {
    pub(super) fn insert_item(self, at: usize, text: &str) {
        let mut text = wide(text);
        let mut item = LVITEMW {
            mask: LVIF_TEXT,
            iItem: index(at),
            pszText: text.as_mut_ptr(),
            ..LVITEMW::default()
        };
        self.send_struct(LVM_INSERTITEMW, 0, &mut item);
    }

    fn set_item_text(self, at: usize, text: &str) {
        let mut text = wide(text);
        let mut item = LVITEMW {
            pszText: text.as_mut_ptr(),
            ..LVITEMW::default()
        };
        self.send_struct(LVM_SETITEMTEXTW, at, &mut item);
    }

    /// The first item with `state`.
    pub(super) fn item_with(self, state: u32) -> Option<usize> {
        // The search starts before the first item.
        let found = self.send(LVM_GETNEXTITEM, usize::MAX, state as isize);
        usize::try_from(found).ok()
    }

    /// `at` may be `usize::MAX`, which names every item.
    pub(super) fn set_item_state(self, at: usize, state: u32, mask: u32) {
        let mut item = LVITEMW {
            state,
            stateMask: mask,
            ..LVITEMW::default()
        };
        self.send_struct(LVM_SETITEMSTATE, at, &mut item);
    }

    /// Select one item, or none.
    pub(super) fn select_item(self, at: Option<usize>) {
        match at {
            Some(at) => {
                let state = LVIS_SELECTED | LVIS_FOCUSED;
                self.set_item_state(at, state, state);
            }
            None => self.set_item_state(usize::MAX, 0, LVIS_SELECTED),
        }
    }

    /// The width of the border at the left and at the top, also before the
    /// control has its size.
    pub(super) fn border(self) -> [i32; 2] {
        let mut around = RECT::default();
        // SAFETY: Reads the styles of this thread's control and writes the
        // frame they give an empty window into `around`.
        unsafe {
            let extended = GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32;
            AdjustWindowRectEx(&raw mut around, self.style(), 0, extended);
        }
        [-around.left, -around.top]
    }

    pub(super) fn client_width(self) -> i32 {
        let mut client = RECT::default();
        // SAFETY: Reads the size of a window into `client`.
        unsafe { GetClientRect(self.0, &raw mut client) };
        client.right
    }
}

/// The list of pages at the side of the window.
#[derive(Clone, Copy)]
pub(super) struct Pages(pub(super) Control);

impl Pages {
    pub(super) const NONE: Self = Self(Control::NONE);

    pub(super) fn add(frame: &mut Builder) -> Self {
        let list = add_list(frame, "", LVS_NOCOLUMNHEADER, 0);
        list.send_struct(LVM_INSERTCOLUMNW, 0, &mut LVCOLUMNW::default());
        Self(list)
    }

    pub(super) fn fill(self, titles: &[String]) {
        if self.0.send(LVM_GETITEMCOUNT, 0, 0) == titles.len() as isize && !titles.is_empty() {
            // The same steps with another state keep the selection.
            for (at, title) in titles.iter().enumerate() {
                self.0.set_item_text(at, title);
            }
            self.0.repaint();
            return;
        }
        self.0.hold(true);
        self.0.send(LVM_DELETEALLITEMS, 0, 0);
        for (at, title) in titles.iter().enumerate() {
            self.0.insert_item(at, title);
        }
        self.0.hold(false);
    }

    pub(super) fn selected(self) -> Option<usize> {
        self.0.item_with(LVNI_SELECTED)
    }

    /// Show `page` as selected, or none.
    pub(super) fn select(self, page: Option<usize>) {
        if self.selected() != page {
            self.0.select_item(page);
        }
    }

    /// Give the titles the width of the list and more height than that of
    /// their text: these few rows are places to click, not lines to read.
    /// The steps of an assistant have two lines each.
    pub(super) fn fit(self, ruler: &Ruler, steps: bool) {
        let width = self.0.client_width();
        self.0.send(LVM_SETCOLUMNWIDTH, 0, width.max(0) as isize);
        // Rows are as tall as the small icons. This list has none, and an
        // image list without images draws nothing.
        let height = if steps {
            2 * ruler.line() + ruler.y(6)
        } else {
            ruler.line() + ruler.y(4)
        };
        let small = LVSIL_SMALL as usize;
        let before = self.0.send(LVM_GETIMAGELIST, small, 0) as HIMAGELIST;
        let mut now = [0; 2];
        // SAFETY: The list owns the images it has and destroys them in the
        // end. It leaves the ones that new images replace to this call.
        unsafe {
            let [x, y] = &mut now;
            if ImageList_GetIconSize(before, x, y) != 0 && now[1] == height {
                return;
            }
            let images = ImageList_Create(1, height, ILC_COLOR, 0, 0);
            if images != 0 {
                self.0.send(LVM_SETIMAGELIST, small, images);
                ImageList_Destroy(before);
            }
        }
    }
}
