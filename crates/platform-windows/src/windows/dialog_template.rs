//! In-memory templates for the platform's owned Win32 dialogs.

use windows_sys::Win32::UI::WindowsAndMessaging::{
    DS_CENTER, DS_MODALFRAME, DS_SETFONT, WS_CAPTION, WS_CHILD, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
};

/// The size of the Windows interface font.
pub(super) const FONT_POINTS: u16 = 9;

// The template starts on a DWORD boundary and each item is also aligned.
// Store UTF-16 words inside DWORD-aligned storage since Vec<u16> only
// guarantees WORD alignment. Win32 on both release targets is little-endian.
#[derive(Default)]
pub(super) struct Template {
    words: Vec<u32>,
    high_word: bool,
}

impl Template {
    pub(super) fn new(title: &str, size: [u16; 2], items: u16) -> Self {
        Self::with_style(title, size, items, 0)
    }

    pub(super) fn with_style(title: &str, size: [u16; 2], items: u16, style: u32) -> Self {
        let frame =
            WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_CENTER as u32 | DS_MODALFRAME as u32 | style;
        Self::with_font(title, size, items, frame, FONT_POINTS)
    }

    /// A template with exactly these styles and a font size in points.
    pub(super) fn with_font(
        title: &str,
        [width, height]: [u16; 2],
        items: u16,
        style: u32,
        points: u16,
    ) -> Self {
        let mut template = Self::default();
        template.dword(DS_SETFONT as u32 | style);
        template.dword(0);
        // Item count, position and dimensions in dialog units, then no menu
        // and the standard dialog class.
        template.push_words(&[items, 0, 0, width, height, 0, 0]);
        template.string(title);
        template.push_word(points);
        template.string("Segoe UI");
        template
    }

    pub(super) fn words(&self) -> &[u32] {
        &self.words
    }

    pub(super) fn item(
        &mut self,
        class: u16,
        id: u16,
        rect: [u16; 4],
        style: u32,
        extended: u32,
        text: &str,
    ) {
        self.item_header(id, rect, style, extended);
        self.push_words(&[u16::MAX, class]);
        self.string(text);
        self.push_word(0);
    }

    pub(super) fn named_item(&mut self, class: &str, id: u16, rect: [u16; 4], style: u32) {
        self.item_header(id, rect, style, 0);
        self.string(class);
        self.push_words(&[0, 0]); // No text or creation data.
    }

    fn item_header(&mut self, id: u16, rect: [u16; 4], style: u32, extended: u32) {
        if self.high_word {
            self.push_word(0);
        }
        self.dword(WS_CHILD | WS_VISIBLE | style);
        self.dword(extended);
        self.push_words(&rect);
        self.push_word(id);
    }

    fn dword(&mut self, value: u32) {
        self.push_word(value as u16);
        self.push_word((value >> 16) as u16);
    }

    fn push_words(&mut self, words: &[u16]) {
        for &word in words {
            self.push_word(word);
        }
    }

    fn push_word(&mut self, word: u16) {
        if self.high_word {
            if let Some(last) = self.words.last_mut() {
                *last |= u32::from(word) << 16;
            }
        } else {
            self.words.push(u32::from(word));
        }
        self.high_word = !self.high_word;
    }

    fn string(&mut self, text: &str) {
        for word in text.encode_utf16().chain([0]) {
            self.push_word(word);
        }
    }
}
