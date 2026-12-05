//! The password dialog's template and geometry (#49), apart from the Win32
//! calls in the private `windows` module so that the bytes and the layout
//! are tested on every platform.
//!
//! A dialog template is native memory: a `DLGTEMPLATE` header with the
//! caption and font, then one `DLGITEMTEMPLATE` per control, each starting
//! on a 4-byte boundary. Values are written in the machine's byte order,
//! and the buffer is a `Vec<u32>` so that its start is 4-byte aligned.

use crate::PasswordPrompt;

// Window, dialog and control styles from WinUser.h. The `windows` module
// checks each against windows-sys when it compiles.
pub(crate) const WS_POPUP: u32 = 0x8000_0000;
pub(crate) const WS_CHILD: u32 = 0x4000_0000;
pub(crate) const WS_VISIBLE: u32 = 0x1000_0000;
pub(crate) const WS_CAPTION: u32 = 0x00C0_0000;
pub(crate) const WS_SYSMENU: u32 = 0x0008_0000;
pub(crate) const WS_GROUP: u32 = 0x0002_0000;
pub(crate) const WS_TABSTOP: u32 = 0x0001_0000;
pub(crate) const WS_EX_CLIENTEDGE: u32 = 0x0200;
pub(crate) const DS_SETFONT: u32 = 0x40;
pub(crate) const DS_MODALFRAME: u32 = 0x80;
pub(crate) const ES_LEFT: u32 = 0x00;
pub(crate) const ES_PASSWORD: u32 = 0x20;
pub(crate) const ES_AUTOHSCROLL: u32 = 0x80;
pub(crate) const BS_PUSHBUTTON: u32 = 0x00;
pub(crate) const BS_DEFPUSHBUTTON: u32 = 0x01;
pub(crate) const BS_AUTOCHECKBOX: u32 = 0x03;
pub(crate) const SS_LEFT: u32 = 0x00;
pub(crate) const SS_NOPREFIX: u32 = 0x80;
pub(crate) const SS_EDITCONTROL: u32 = 0x2000;

/// The predefined window class atoms a template may name.
const BUTTON: u16 = 0x0080;
const EDIT: u16 = 0x0081;
const STATIC: u16 = 0x0082;

/// Control IDs. OK and Cancel use the IDs the dialog manager sends for
/// Enter and Escape.
pub(crate) const IDOK: u16 = 1;
pub(crate) const IDCANCEL: u16 = 2;
pub(crate) const HEADING: u16 = 100;
pub(crate) const DETAIL: u16 = 101;
pub(crate) const FIELD_LABEL: u16 = 102;
pub(crate) const FIELD: u16 = 103;
pub(crate) const CONFIRM_LABEL: u16 = 104;
pub(crate) const CONFIRM: u16 = 105;
/// The line saying whether the two fields match.
pub(crate) const MATCH: u16 = 106;
pub(crate) const REVEAL: u16 = 107;
pub(crate) const SUGGEST: u16 = 108;
pub(crate) const REMEMBER: u16 = 109;

/// The client width in dialog units: room for an archive name in the
/// heading before it wraps.
pub(crate) const WIDTH: i32 = 232;

/// The face and size the dialog's controls use.
pub(crate) struct Font<'a> {
    pub face: &'a str,
    pub points: u16,
}

/// The system message font's size in points, from its `lfHeight` at
/// 96 DPI. A positive height measures the cell rather than the characters;
/// that and an absurd size give None, and the caller takes the default.
pub(crate) fn points_at_96_dpi(height: i32) -> Option<u16> {
    if height >= 0 {
        return None;
    }
    let points = mul_div(-height, 72, 96);
    u16::try_from(points)
        .ok()
        .filter(|points| (6..=36).contains(points))
}

/// `number * numerator / denominator`, rounded half away from zero, as
/// Win32 `MulDiv` and `MapDialogRect` round.
pub(crate) fn mul_div(number: i32, numerator: i32, denominator: i32) -> i32 {
    if denominator == 0 {
        return 0;
    }
    let product = i64::from(number) * i64::from(numerator);
    let denominator = i64::from(denominator);
    let half = denominator.abs() / 2;
    let rounded = if (product < 0) == (denominator < 0) {
        (product.abs() + half) / denominator.abs()
    } else {
        -((product.abs() + half) / denominator.abs())
    };
    i32::try_from(rounded).unwrap_or(if rounded < 0 { i32::MIN } else { i32::MAX })
}

/// The heading's font height: the dialog font's `base`, scaled as the
/// theme's main instruction is to its body text. Without both theme
/// heights it is a third larger, as 12 pt is to 9 pt.
pub(crate) fn heading_height(base: i32, main: Option<i32>, body: Option<i32>) -> i32 {
    match (main, body) {
        (Some(main), Some(body)) if main != 0 && body != 0 && (main < 0) == (body < 0) => {
            mul_div(base, main, body)
        }
        _ => mul_div(base, 4, 3),
    }
}

/// The text of each control, as the template writes it.
pub(crate) struct Texts {
    pub heading: String,
    pub detail: String,
    /// The password field's label, with its access key.
    pub field: String,
    pub confirm: Option<String>,
    /// For a new password, with the confirmation: the Show password check
    /// box and the Suggest button, each with its access key.
    pub aids: Option<(String, String)>,
    /// The remember check box, with its access key.
    pub remember: Option<String>,
    pub accept: String,
    pub cancel: String,
}

impl Texts {
    pub(crate) fn new(prompt: &PasswordPrompt<'_>) -> Self {
        let mut used = Vec::new();
        let field = label(prompt.field, &mut used);
        let confirm = prompt.confirm.map(|text| label(text, &mut used));
        let aids = prompt
            .new_password
            .as_ref()
            .filter(|_| confirm.is_some())
            .map(|aids| {
                let reveal = mnemonic(aids.reveal, &mut used);
                (reveal, mnemonic(aids.suggest, &mut used))
            });
        let remember = prompt.remember.map(|(text, _)| mnemonic(text, &mut used));
        Self {
            heading: prompt.heading.to_owned(),
            detail: prompt.detail.to_owned(),
            field,
            confirm,
            aids,
            remember,
            accept: literal(prompt.accept),
            cancel: literal(prompt.cancel),
        }
    }
}

/// A label for a field: its text with an access key, see [`mnemonic`], and
/// a colon at the end, as Windows labels text boxes.
fn label(text: &str, used: &mut Vec<char>) -> String {
    let mut label = mnemonic(text, used);
    if !(label.ends_with(':') || label.ends_with('\u{ff1a}')) {
        label.push(':');
    }
    label
}

/// `text` with an `&` before the first letter or digit that no earlier
/// control uses, so Alt with it chooses the control. A literal `&` is
/// doubled.
fn mnemonic(text: &str, used: &mut Vec<char>) -> String {
    fn fold(letter: char) -> char {
        letter.to_lowercase().next().unwrap_or(letter)
    }
    let key = text
        .char_indices()
        .find(|(_, letter)| letter.is_alphanumeric() && !used.contains(&fold(*letter)));
    if let Some((_, letter)) = key {
        used.push(fold(letter));
    }
    let mut label = String::with_capacity(text.len() + 3);
    for (index, letter) in text.char_indices() {
        if key.is_some_and(|(at, _)| at == index) {
            label.push('&');
        }
        if letter == '&' {
            label.push('&');
        }
        label.push(letter);
    }
    label
}

/// A button label shown as given: OK and Cancel take no access key, since
/// Enter and Escape choose them.
fn literal(text: &str) -> String {
    text.replace('&', "&&")
}

/// `text` as NUL-terminated UTF-16. A NUL inside would end the string
/// early, so it is dropped.
pub(crate) fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|unit| *unit != 0)
        .chain(std::iter::once(0))
        .collect()
}

/// A rectangle in client coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Spacing from the Windows layout guidelines, in dialog units, or the
/// same in pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Spacing {
    pub margin_x: i32,
    pub margin_y: i32,
    /// Between the heading and the detail.
    pub paragraph: i32,
    /// Between the text and the first field's label.
    pub group: i32,
    /// Between a label and its field below it.
    pub label: i32,
    /// Between the first field and the second field's label.
    pub fields: i32,
    /// Between the last field and the buttons.
    pub buttons_above: i32,
    pub button_gap: i32,
    pub button_width: i32,
    /// Added to each side of a button label wider than the minimum.
    pub button_padding: i32,
    pub button_height: i32,
    pub edit_height: i32,
    /// A check box with one line of text.
    pub check_height: i32,
    /// One line of text in the dialog font.
    pub line: i32,
}

impl Spacing {
    pub(crate) const DIALOG_UNITS: Self = Self {
        margin_x: 7,
        margin_y: 7,
        paragraph: 4,
        group: 7,
        label: 3,
        fields: 7,
        buttons_above: 11,
        button_gap: 4,
        button_width: 50,
        button_padding: 6,
        button_height: 14,
        edit_height: 14,
        check_height: 10,
        line: 8,
    };

    /// These dialog units in pixels, for a dialog whose `MapDialogRect`
    /// gives `base_x` pixels for 4 horizontal units and `base_y` for 8
    /// vertical ones.
    pub(crate) fn in_pixels(&self, base_x: i32, base_y: i32) -> Self {
        let x = |units| mul_div(units, base_x, 4);
        let y = |units| mul_div(units, base_y, 8);
        Self {
            margin_x: x(self.margin_x),
            margin_y: y(self.margin_y),
            paragraph: y(self.paragraph),
            group: y(self.group),
            label: y(self.label),
            fields: y(self.fields),
            buttons_above: y(self.buttons_above),
            button_gap: x(self.button_gap),
            button_width: x(self.button_width),
            button_padding: x(self.button_padding),
            button_height: y(self.button_height),
            edit_height: y(self.edit_height),
            check_height: y(self.check_height),
            line: y(self.line),
        }
    }
}

/// The heights the text needs.
pub(crate) struct Heights {
    pub heading: i32,
    /// Zero when there is no detail.
    pub detail: i32,
    pub field: i32,
    pub confirm: Option<i32>,
    /// For a new password: the width the Suggest button's label needs.
    /// The match line is one line high.
    pub suggest: Option<i32>,
    /// The remember check box is shown.
    pub remember: bool,
}

/// Where each control goes.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Layout {
    pub heading: Frame,
    pub detail: Option<Frame>,
    pub field_label: Frame,
    pub field: Frame,
    /// The second field's label and field.
    pub confirm: Option<(Frame, Frame)>,
    /// The match line, the Show password check box and the Suggest button.
    pub aids: Option<(Frame, Frame, Frame)>,
    pub remember: Option<Frame>,
    pub accept: Frame,
    pub cancel: Frame,
    /// The client height that holds them and the bottom margin.
    pub height: i32,
}

/// Stack the text and fields from the top, each field under its label,
/// and put OK then Cancel at the bottom right. `buttons` gives the width
/// each button label needs; neither is narrower than the minimum.
pub(crate) fn layout(
    width: i32,
    spacing: &Spacing,
    heights: &Heights,
    buttons: (i32, i32),
) -> Layout {
    let x = spacing.margin_x;
    let text_width = (width - 2 * spacing.margin_x).max(1);
    let row = |y: i32, height: i32| Frame {
        x,
        y,
        width: text_width,
        height,
    };
    let mut y = spacing.margin_y;
    let heading = row(y, heights.heading);
    y += heights.heading;
    let detail = if heights.detail > 0 {
        y += spacing.paragraph;
        let frame = row(y, heights.detail);
        y += heights.detail;
        Some(frame)
    } else {
        None
    };
    y += spacing.group;
    let field_label = row(y, heights.field);
    y += heights.field + spacing.label;
    let field = row(y, spacing.edit_height);
    y += spacing.edit_height;
    let confirm = if let Some(label_height) = heights.confirm {
        y += spacing.fields;
        let label = row(y, label_height);
        y += label_height + spacing.label;
        let edit = row(y, spacing.edit_height);
        y += spacing.edit_height;
        Some((label, edit))
    } else {
        None
    };
    // The match line under the fields, then Show password at the left and
    // Suggest at the right on one row.
    let aids = heights
        .suggest
        .filter(|_| confirm.is_some())
        .map(|label_width| {
            y += spacing.label;
            let line = row(y, spacing.line);
            y += spacing.line + spacing.paragraph;
            let suggest_width = label_width.max(spacing.button_width);
            let suggest = Frame {
                x: width - spacing.margin_x - suggest_width,
                y,
                width: suggest_width,
                height: spacing.button_height,
            };
            let reveal = Frame {
                x,
                y: y + (spacing.button_height - spacing.check_height) / 2,
                width: (suggest.x - spacing.button_gap - x).max(1),
                height: spacing.check_height,
            };
            y += spacing.button_height;
            (line, reveal, suggest)
        });
    let remember = heights.remember.then(|| {
        y += spacing.fields;
        let frame = row(y, spacing.check_height);
        y += spacing.check_height;
        frame
    });
    y += spacing.buttons_above;
    let cancel_width = buttons.1.max(spacing.button_width);
    let accept_width = buttons.0.max(spacing.button_width);
    let cancel = Frame {
        x: width - spacing.margin_x - cancel_width,
        y,
        width: cancel_width,
        height: spacing.button_height,
    };
    let accept = Frame {
        x: cancel.x - spacing.button_gap - accept_width,
        y,
        width: accept_width,
        height: spacing.button_height,
    };
    y += spacing.button_height + spacing.margin_y;
    Layout {
        heading,
        detail,
        field_label,
        field,
        confirm,
        aids,
        remember,
        accept,
        cancel,
        height: y,
    }
}

/// The top-left corner that centers `dialog` on `owner`, or on the work
/// area without an owner, kept inside the work area.
pub(crate) fn centered(dialog: Frame, owner: Option<Frame>, work: Frame) -> (i32, i32) {
    let anchor = owner.unwrap_or(work);
    let along = |start: i32, extent: i32, size: i32, low: i32, room: i32| {
        let centered = start + (extent - size) / 2;
        centered.min(low + room - size).max(low)
    };
    (
        along(anchor.x, anchor.width, dialog.width, work.x, work.width),
        along(anchor.y, anchor.height, dialog.height, work.y, work.height),
    )
}

/// The lines `text` takes at `per_line` average characters, for the
/// template's first layout before the dialog measures its text.
fn estimated_lines(text: &str, per_line: i32) -> i32 {
    let characters = i32::try_from(text.chars().count()).unwrap_or(i32::MAX);
    if characters == 0 {
        return 0;
    }
    let per_line = per_line.max(1);
    (characters - 1) / per_line + 1
}

/// The template, laid out in dialog units with estimated text heights.
/// The dialog measures its text and lays itself out again once its font
/// exists.
pub(crate) fn template(title: &str, texts: &Texts, font: &Font<'_>) -> Vec<u32> {
    let spacing = Spacing::DIALOG_UNITS;
    let text_width = WIDTH - 2 * spacing.margin_x;
    // An average character is 4 horizontal units wide in the dialog font
    // and a line 8 units high; the heading's font is a third larger.
    let heading_lines = estimated_lines(&texts.heading, text_width * 3 / 16).max(1);
    let width = |label: &str| estimated_lines(label, 1) * 4 + 2 * spacing.button_padding;
    let heights = Heights {
        heading: heading_lines * (spacing.line * 4 + 2) / 3,
        detail: estimated_lines(&texts.detail, text_width / 4) * spacing.line,
        field: spacing.line,
        confirm: texts.confirm.as_ref().map(|_| spacing.line),
        suggest: texts.aids.as_ref().map(|(_, suggest)| width(suggest)),
        remember: texts.remember.is_some(),
    };
    let layout = layout(
        WIDTH,
        &spacing,
        &heights,
        (width(&texts.accept), width(&texts.cancel)),
    );

    let mut out = Writer(Vec::new());
    let count = 6
        + if texts.confirm.is_some() { 2 } else { 0 }
        + if layout.aids.is_some() { 3 } else { 0 }
        + u16::from(layout.remember.is_some());
    out.u32(WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_SETFONT);
    out.u32(0);
    out.u16(count);
    out.frame(Frame {
        x: 0,
        y: 0,
        width: WIDTH,
        height: layout.height,
    });
    out.u16(0); // no menu
    out.u16(0); // the predefined dialog class
    out.text(title);
    out.u16(font.points);
    out.text(font.face);

    let paragraph = WS_CHILD | SS_LEFT | SS_NOPREFIX | SS_EDITCONTROL;
    let label = WS_CHILD | WS_VISIBLE | SS_LEFT;
    let edit = WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_LEFT | ES_PASSWORD | ES_AUTOHSCROLL;
    out.item(
        paragraph | WS_VISIBLE | WS_GROUP,
        0,
        layout.heading,
        HEADING,
        STATIC,
        &texts.heading,
    );
    let detail_style = if layout.detail.is_some() {
        paragraph | WS_VISIBLE
    } else {
        paragraph
    };
    out.item(
        detail_style,
        0,
        layout.detail.unwrap_or_default(),
        DETAIL,
        STATIC,
        &texts.detail,
    );
    out.item(
        label,
        0,
        layout.field_label,
        FIELD_LABEL,
        STATIC,
        &texts.field,
    );
    out.item(edit, WS_EX_CLIENTEDGE, layout.field, FIELD, EDIT, "");
    if let (Some(text), Some((label_frame, edit_frame))) = (&texts.confirm, layout.confirm) {
        out.item(label, 0, label_frame, CONFIRM_LABEL, STATIC, text);
        out.item(edit, WS_EX_CLIENTEDGE, edit_frame, CONFIRM, EDIT, "");
    }
    let button = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let check = button | BS_AUTOCHECKBOX;
    if let (Some((reveal, suggest)), Some((line, reveal_frame, suggest_frame))) =
        (&texts.aids, layout.aids)
    {
        // Empty until the fields hold text; the dialog fills it.
        out.item(
            WS_CHILD | WS_VISIBLE | SS_LEFT | SS_NOPREFIX,
            0,
            line,
            MATCH,
            STATIC,
            "",
        );
        out.item(check, 0, reveal_frame, REVEAL, BUTTON, reveal);
        out.item(
            button | BS_PUSHBUTTON,
            0,
            suggest_frame,
            SUGGEST,
            BUTTON,
            suggest,
        );
    }
    if let (Some(text), Some(frame)) = (&texts.remember, layout.remember) {
        out.item(check, 0, frame, REMEMBER, BUTTON, text);
    }
    out.item(
        button | WS_GROUP | BS_DEFPUSHBUTTON,
        0,
        layout.accept,
        IDOK,
        BUTTON,
        &texts.accept,
    );
    out.item(
        button | BS_PUSHBUTTON,
        0,
        layout.cancel,
        IDCANCEL,
        BUTTON,
        &texts.cancel,
    );
    out.finish()
}

struct Writer(Vec<u8>);

impl Writer {
    fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_ne_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_ne_bytes());
    }

    fn coordinate(&mut self, value: i32) {
        let value = i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX });
        self.0.extend_from_slice(&value.to_ne_bytes());
    }

    fn frame(&mut self, frame: Frame) {
        self.coordinate(frame.x);
        self.coordinate(frame.y);
        self.coordinate(frame.width);
        self.coordinate(frame.height);
    }

    fn text(&mut self, text: &str) {
        for unit in utf16(text) {
            self.u16(unit);
        }
    }

    fn align(&mut self) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
    }

    fn item(&mut self, style: u32, extended: u32, frame: Frame, id: u16, class: u16, text: &str) {
        self.align();
        self.u32(style);
        self.u32(extended);
        self.frame(frame);
        self.u16(id);
        self.u16(0xFFFF);
        self.u16(class);
        self.text(text);
        self.u16(0); // no creation data
    }

    fn finish(mut self) -> Vec<u32> {
        self.align();
        let (words, rest) = self.0.as_chunks::<4>();
        debug_assert!(rest.is_empty());
        words.iter().map(|word| u32::from_ne_bytes(*word)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(confirm: Option<&'static str>) -> PasswordPrompt<'static> {
        PasswordPrompt {
            title: "ArcForge",
            heading: "Enter the password for “locked.rar”.",
            detail: "The archive's file names are encrypted.",
            field: "Password",
            confirm,
            accept: "OK",
            cancel: "Cancel",
            close_requested: None,
            remember: None,
            new_password: None,
        }
    }

    fn aids() -> crate::NewPasswordControls<'static> {
        crate::NewPasswordControls {
            suggest: "Suggest",
            reveal: "Show password",
            matching: "The passwords match.",
            differing: "The passwords do not match.",
            make_suggestion: Box::new(|_| false),
        }
    }

    struct Reader<'a> {
        bytes: &'a [u8],
        at: usize,
    }

    impl Reader<'_> {
        fn u16(&mut self) -> u16 {
            let value = u16::from_ne_bytes([self.bytes[self.at], self.bytes[self.at + 1]]);
            self.at += 2;
            value
        }

        fn u32(&mut self) -> u32 {
            let bytes = &self.bytes[self.at..self.at + 4];
            self.at += 4;
            u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        }

        fn frame(&mut self) -> [i16; 4] {
            [0; 4].map(|_: i16| self.u16() as i16)
        }

        fn text(&mut self) -> String {
            let mut units = Vec::new();
            loop {
                match self.u16() {
                    0 => return String::from_utf16(&units).unwrap(),
                    unit => units.push(unit),
                }
            }
        }
    }

    #[derive(Debug)]
    struct Item {
        style: u32,
        extended: u32,
        frame: [i16; 4],
        id: u16,
        class: u16,
        text: String,
    }

    /// Read the template back as the dialog manager would.
    fn parse(words: &[u32]) -> (u32, [i16; 4], String, u16, String, Vec<Item>) {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        let mut reader = Reader {
            bytes: &bytes,
            at: 0,
        };
        let style = reader.u32();
        assert_eq!(reader.u32(), 0, "extended style");
        let count = reader.u16();
        let frame = reader.frame();
        assert_eq!(reader.u16(), 0, "menu");
        assert_eq!(reader.u16(), 0, "class");
        let title = reader.text();
        let points = reader.u16();
        let face = reader.text();
        let items = (0..count)
            .map(|_| {
                reader.at = reader.at.next_multiple_of(4);
                let style = reader.u32();
                let extended = reader.u32();
                let frame = reader.frame();
                let id = reader.u16();
                assert_eq!(reader.u16(), 0xFFFF, "class atom marker");
                let class = reader.u16();
                let text = reader.text();
                assert_eq!(reader.u16(), 0, "creation data");
                Item {
                    style,
                    extended,
                    frame,
                    id,
                    class,
                    text,
                }
            })
            .collect();
        assert!(bytes.len() - reader.at < 4, "trailing bytes");
        (style, frame, title, points, face, items)
    }

    #[test]
    fn template_is_a_modal_dialog_in_the_given_font_with_one_password_field() {
        let texts = Texts::new(&prompt(None));
        let font = Font {
            face: "Segoe UI",
            points: 9,
        };
        let (style, frame, title, points, face, items) =
            parse(&template("ArcForge", &texts, &font));
        assert_eq!(
            style,
            WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_SETFONT
        );
        assert_eq!(frame[2], WIDTH as i16);
        assert_eq!(
            (title.as_str(), points, face.as_str()),
            ("ArcForge", 9, "Segoe UI")
        );
        let order: Vec<(u16, u16)> = items.iter().map(|item| (item.id, item.class)).collect();
        assert_eq!(
            order,
            [
                (HEADING, STATIC),
                (DETAIL, STATIC),
                (FIELD_LABEL, STATIC),
                (FIELD, EDIT),
                (IDOK, BUTTON),
                (IDCANCEL, BUTTON),
            ]
        );
        let field = &items[3];
        assert_eq!(
            field.style,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL
        );
        assert_eq!(field.extended, WS_EX_CLIENTEDGE);
        assert_eq!(field.text, "");
        assert_eq!(items[2].text, "&Password:");
        assert_eq!(items[0].text, "Enter the password for “locked.rar”.");
        assert_ne!(
            items[0].style & SS_NOPREFIX,
            0,
            "an & in a name stays literal"
        );
        assert_eq!(items[4].style & 0xF, BS_DEFPUSHBUTTON);
        assert_eq!(items[5].style & 0xF, BS_PUSHBUTTON);
        // Only the fields and buttons are tab stops; the first is the
        // password, where the dialog manager puts the focus.
        let stops: Vec<u16> = items
            .iter()
            .filter(|item| item.style & WS_TABSTOP != 0)
            .map(|item| item.id)
            .collect();
        assert_eq!(stops, [FIELD, IDOK, IDCANCEL]);
        // OK, then Cancel at the right margin, on the bottom row.
        let (ok, cancel) = (items[4].frame, items[5].frame);
        assert_eq!(cancel[0] + cancel[2], WIDTH as i16 - 7);
        assert_eq!(ok[0] + ok[2] + 4, cancel[0]);
        assert_eq!((ok[2], ok[3]), (50, 14));
        assert_eq!(cancel[1] + cancel[3] + 7, frame[3]);
    }

    #[test]
    fn a_new_password_gets_a_second_field_with_its_own_access_key() {
        let mut new = prompt(Some("Password again"));
        new.detail = "";
        let texts = Texts::new(&new);
        let font = Font {
            face: "Yu Gothic UI",
            points: 9,
        };
        let (_, _, _, _, _, items) = parse(&template("ArcForge", &texts, &font));
        let ids: Vec<u16> = items.iter().map(|item| item.id).collect();
        assert_eq!(
            ids,
            [
                HEADING,
                DETAIL,
                FIELD_LABEL,
                FIELD,
                CONFIRM_LABEL,
                CONFIRM,
                IDOK,
                IDCANCEL
            ]
        );
        assert_eq!(items[4].text, "P&assword again:");
        assert_ne!(items[5].style & ES_PASSWORD, 0);
        assert_eq!(items[1].style & WS_VISIBLE, 0, "an empty detail is hidden");
        assert!(items[4].frame[1] > items[3].frame[1] + items[3].frame[3]);
    }

    #[test]
    fn labels_and_buttons_escape_ampersands_and_text_drops_nul() {
        let mut odd = prompt(Some("R&D key:"));
        odd.field = "&Key";
        odd.accept = "Save & Open";
        odd.title = "Arc\0Forge";
        let texts = Texts::new(&odd);
        assert_eq!(texts.field, "&&&Key:");
        assert_eq!(texts.confirm.as_deref(), Some("&R&&D key:"));
        assert_eq!(texts.accept, "Save && Open");
        let font = Font {
            face: "Segoe UI",
            points: 9,
        };
        let (_, _, title, _, _, _) = parse(&template(odd.title, &texts, &font));
        assert_eq!(title, "ArcForge");
        assert_eq!(utf16("a\0b"), [u16::from(b'a'), u16::from(b'b'), 0]);
    }

    fn spacing() -> Spacing {
        Spacing::DIALOG_UNITS.in_pixels(7, 15)
    }

    #[test]
    fn layout_stacks_text_and_fields_and_puts_buttons_bottom_right() {
        let spacing = spacing();
        let heights = Heights {
            heading: 42,
            detail: 15,
            field: 15,
            confirm: Some(15),
            suggest: None,
            remember: false,
        };
        let layout = layout(406, &spacing, &heights, (40, 120));
        assert_eq!(
            layout.heading,
            Frame {
                x: 12,
                y: 13,
                width: 382,
                height: 42
            }
        );
        let detail = layout.detail.unwrap();
        assert_eq!(detail.y, 13 + 42 + spacing.paragraph);
        assert_eq!(layout.field_label.y, detail.y + 15 + spacing.group);
        assert_eq!(layout.field.y, layout.field_label.y + 15 + spacing.label);
        let (label, edit) = layout.confirm.unwrap();
        assert_eq!(
            label.y,
            layout.field.y + spacing.edit_height + spacing.fields
        );
        assert_eq!(edit.height, spacing.edit_height);
        // A wide Cancel keeps its label's width; OK keeps the minimum.
        assert_eq!(layout.cancel.width, 120);
        assert_eq!(layout.accept.width, spacing.button_width);
        assert_eq!(
            layout.cancel.x + layout.cancel.width,
            406 - spacing.margin_x
        );
        assert_eq!(
            layout.accept.x + layout.accept.width + spacing.button_gap,
            layout.cancel.x
        );
        assert_eq!(
            layout.cancel.y,
            edit.y + edit.height + spacing.buttons_above
        );
        assert_eq!(
            layout.height,
            layout.cancel.y + spacing.button_height + spacing.margin_y
        );
    }

    #[test]
    fn layout_without_detail_or_confirmation_closes_the_gap() {
        let spacing = spacing();
        let heights = Heights {
            heading: 21,
            detail: 0,
            field: 15,
            confirm: None,
            suggest: None,
            remember: false,
        };
        let layout = layout(406, &spacing, &heights, (0, 0));
        assert_eq!(layout.detail, None);
        assert_eq!(layout.confirm, None);
        assert_eq!(layout.aids, None);
        assert_eq!(layout.remember, None);
        assert_eq!(layout.field_label.y, spacing.margin_y + 21 + spacing.group);
    }

    #[test]
    fn a_new_password_offers_a_match_line_show_password_and_suggest_then_remember() {
        let mut new = prompt(Some("Confirm password"));
        new.new_password = Some(aids());
        new.remember = Some(("Remember in Credential Manager", false));
        let texts = Texts::new(&new);
        assert_eq!(
            texts
                .aids
                .as_ref()
                .map(|(reveal, suggest)| (reveal.as_str(), suggest.as_str())),
            Some(("&Show password", "S&uggest"))
        );
        assert_eq!(
            texts.remember.as_deref(),
            Some("&Remember in Credential Manager")
        );
        let font = Font {
            face: "Segoe UI",
            points: 9,
        };
        let (_, frame, _, _, _, items) = parse(&template("ArcForge", &texts, &font));
        let ids: Vec<u16> = items.iter().map(|item| item.id).collect();
        assert_eq!(
            ids,
            [
                HEADING,
                DETAIL,
                FIELD_LABEL,
                FIELD,
                CONFIRM_LABEL,
                CONFIRM,
                MATCH,
                REVEAL,
                SUGGEST,
                REMEMBER,
                IDOK,
                IDCANCEL
            ]
        );
        let by_id = |id| items.iter().find(|item| item.id == id).unwrap();
        assert_eq!(by_id(MATCH).text, "", "the dialog fills the match line");
        assert_eq!(by_id(MATCH).style & WS_TABSTOP, 0);
        assert_eq!(by_id(REVEAL).style & 0xF, BS_AUTOCHECKBOX);
        assert_eq!(by_id(REMEMBER).style & 0xF, BS_AUTOCHECKBOX);
        assert_eq!(by_id(SUGGEST).style & 0xF, BS_PUSHBUTTON);
        // Tab order: the fields, Show password, Suggest, Remember, OK, Cancel.
        let stops: Vec<u16> = items
            .iter()
            .filter(|item| item.style & WS_TABSTOP != 0)
            .map(|item| item.id)
            .collect();
        assert_eq!(
            stops,
            [FIELD, CONFIRM, REVEAL, SUGGEST, REMEMBER, IDOK, IDCANCEL]
        );
        // Suggest ends at the right margin on the row of Show password,
        // and Remember sits between it and the buttons.
        let (reveal, suggest, remember, ok) = (
            by_id(REVEAL).frame,
            by_id(SUGGEST).frame,
            by_id(REMEMBER).frame,
            by_id(IDOK).frame,
        );
        assert_eq!(suggest[0] + suggest[2], WIDTH as i16 - 7);
        assert!(reveal[0] + reveal[2] < suggest[0]);
        assert!(reveal[1] >= suggest[1] && reveal[1] + reveal[3] <= suggest[1] + suggest[3]);
        assert!(remember[1] > suggest[1] + suggest[3]);
        assert!(ok[1] > remember[1] + remember[3]);
        assert_eq!(ok[1] + ok[3] + 7, frame[3]);
    }

    #[test]
    fn an_open_prompt_offers_only_remember_and_aids_need_a_confirmation() {
        let mut open = prompt(None);
        open.remember = Some(("Remember in Credential Manager", true));
        // Without a second field there is nothing to match or suggest into.
        open.new_password = Some(aids());
        let texts = Texts::new(&open);
        assert!(texts.aids.is_none());
        let font = Font {
            face: "Segoe UI",
            points: 9,
        };
        let (_, _, _, _, _, items) = parse(&template("ArcForge", &texts, &font));
        let ids: Vec<u16> = items.iter().map(|item| item.id).collect();
        assert_eq!(
            ids,
            [
                HEADING,
                DETAIL,
                FIELD_LABEL,
                FIELD,
                REMEMBER,
                IDOK,
                IDCANCEL
            ]
        );
    }

    #[test]
    fn layout_puts_the_aids_under_the_fields_and_remember_above_the_buttons() {
        let spacing = spacing();
        let heights = Heights {
            heading: 21,
            detail: 15,
            field: 15,
            confirm: Some(15),
            suggest: Some(60),
            remember: true,
        };
        let layout = layout(406, &spacing, &heights, (0, 0));
        let (_, edit) = layout.confirm.unwrap();
        let (line, reveal, suggest) = layout.aids.unwrap();
        assert_eq!(line.y, edit.y + edit.height + spacing.label);
        assert_eq!(line.height, spacing.line);
        assert_eq!(suggest.y, line.y + line.height + spacing.paragraph);
        assert_eq!(
            suggest.width, spacing.button_width,
            "a short label keeps the minimum"
        );
        assert_eq!(suggest.x + suggest.width, 406 - spacing.margin_x);
        assert_eq!(reveal.x, spacing.margin_x);
        assert_eq!(reveal.x + reveal.width + spacing.button_gap, suggest.x);
        let remember = layout.remember.unwrap();
        assert_eq!(remember.y, suggest.y + suggest.height + spacing.fields);
        assert_eq!(remember.height, spacing.check_height);
        assert_eq!(
            layout.accept.y,
            remember.y + remember.height + spacing.buttons_above
        );
    }

    #[test]
    fn dialog_units_convert_as_map_dialog_rect_rounds() {
        let pixels = Spacing::DIALOG_UNITS.in_pixels(7, 15);
        assert_eq!(pixels.margin_x, 12); // 7 * 7 / 4 = 12.25
        assert_eq!(pixels.margin_y, 13); // 7 * 15 / 8 = 13.125
        assert_eq!(pixels.button_width, 88); // 50 * 7 / 4 = 87.5
        assert_eq!(pixels.edit_height, 26); // 14 * 15 / 8 = 26.25
        assert_eq!(mul_div(-12, 72, 96), -9);
        assert_eq!(mul_div(5, 1, 0), 0);
    }

    #[test]
    fn message_font_size_comes_from_its_height_at_96_dpi() {
        assert_eq!(points_at_96_dpi(-12), Some(9));
        assert_eq!(points_at_96_dpi(-16), Some(12));
        assert_eq!(points_at_96_dpi(15), None);
        assert_eq!(points_at_96_dpi(-500), None);
    }

    #[test]
    fn heading_follows_the_theme_ratio_or_is_a_third_larger() {
        assert_eq!(heading_height(-15, Some(-16), Some(-12)), -20);
        assert_eq!(heading_height(-15, None, Some(-12)), -20);
        assert_eq!(heading_height(-12, Some(-21), Some(-12)), -21);
        assert_eq!(heading_height(-12, Some(16), Some(-12)), -16);
    }

    #[test]
    fn dialog_is_centered_on_its_owner_inside_the_work_area() {
        let work = Frame {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let dialog = Frame {
            x: 0,
            y: 0,
            width: 400,
            height: 200,
        };
        let owner = Frame {
            x: 100,
            y: 100,
            width: 1000,
            height: 600,
        };
        assert_eq!(centered(dialog, Some(owner), work), (400, 300));
        let corner = Frame {
            x: 1700,
            y: 900,
            width: 300,
            height: 200,
        };
        assert_eq!(centered(dialog, Some(corner), work), (1520, 840));
        assert_eq!(centered(dialog, None, work), (760, 420));
        let left = Frame {
            x: -800,
            y: 0,
            width: 300,
            height: 200,
        };
        assert_eq!(centered(dialog, Some(left), work), (0, 0));
    }
}
