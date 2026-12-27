//! The rows of a page that are more than a label with a control beside it:
//! radio buttons, a slider, the title of rows on demand, a note with a way
//! out, and the fields for a new password.

use std::cell::RefCell;
use std::rc::Rc;

use arcforge_form::{Control, RadioOption, Row};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSAccessibility, NSBezelStyle, NSButton, NSButtonType, NSColor, NSControl,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSImage, NSImageView, NSSlider,
    NSTextAlignment, NSTextField, NSTickMarkPosition, NSView,
};
use objc2_foundation::{MainThreadMarker, NSSize};

use super::host::FormHost;
use super::page::{Labels, place, text_size};
use super::password::PasswordPane;
use super::{rect, tag_of, text, view};

/// The space over and under what a row holds.
const ROW_SPACE: f64 = 10.0;
/// The text of a radio button begins here, and so does the line under it.
const RADIO_TEXT: f64 = 20.0;
const BETWEEN_OPTIONS: f64 = 10.0;
const UNDER_OPTION: f64 = 2.0;
const SYMBOL: f64 = 18.0;
const BESIDE_SYMBOL: f64 = 8.0;
const BESIDE_BUTTON: f64 = 12.0;
/// The most a button in a note may take.
const BUTTON_SHARE: f64 = 0.4;
/// The share of a row that the password fields take.
const FIELDS_SHARE: f64 = 0.55;

pub(super) struct Block {
    pub(super) key: u16,
    kind: Kind,
}

enum Kind {
    Radio {
        /// Radio buttons with the same parent and action exclude each other.
        group: Retained<NSView>,
        options: Vec<(Retained<NSButton>, Retained<NSTextField>)>,
    },
    Scale {
        labels: Labels,
        value: Retained<NSTextField>,
        slider: Retained<NSSlider>,
        ends: [Retained<NSTextField>; 2],
        stops: RefCell<Vec<String>>,
    },
    Disclosure {
        triangle: Retained<NSButton>,
        title: Retained<NSButton>,
    },
    Note {
        labels: Labels,
        symbol: Option<Retained<NSImageView>>,
        warning: bool,
        button: Option<Retained<NSButton>>,
    },
    Password {
        labels: Labels,
        pane: Rc<PasswordPane>,
    },
}

fn small_label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&text(""), mtm);
    label.setSelectable(false);
    label.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label
}

fn set_label(label: &NSTextField, value: &str) -> bool {
    let changed = label.stringValue().to_string() != value;
    if changed {
        label.setStringValue(&text(value));
    }
    changed
}

fn state(on: bool) -> isize {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

fn name(control: &NSControl, key: u16, part: &str) {
    control.setTag(tag_of(key));
    control.setAccessibilityIdentifier(Some(&text(&format!("row.{key}{part}"))));
}

impl Block {
    /// The views of a row that is one of these, or `None`.
    pub(super) fn new(host: &FormHost, row: &Row) -> Option<Self> {
        let mtm = host.mtm();
        let key = row.key;
        let kind = match &row.control {
            Control::Radio { options, .. } => {
                let group = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
                let options = (0..options.len())
                    .map(|index| {
                        // SAFETY: The host outlives the window's use of the
                        // button, which holds it weakly, and the action
                        // takes one NSButton sender.
                        let button = unsafe {
                            NSButton::radioButtonWithTitle_target_action(
                                &text(""),
                                Some(host),
                                Some(sel!(formRadio:)),
                                mtm,
                            )
                        };
                        name(&button, key, &format!(".option.{index}"));
                        let detail = small_label(mtm);
                        group.addSubview(&button);
                        group.addSubview(&detail);
                        (button, detail)
                    })
                    .collect();
                group.setAccessibilityElement(true);
                group.setAccessibilityRole(Some(&text("AXRadioGroup")));
                Kind::Radio { group, options }
            }
            Control::Scale { .. } => {
                let slider = NSSlider::new(mtm);
                slider.setMinValue(0.0);
                slider.setTickMarkPosition(NSTickMarkPosition::Below);
                slider.setAllowsTickMarkValuesOnly(true);
                // SAFETY: As above, with an NSSlider sender.
                unsafe {
                    slider.setTarget(Some(host));
                    slider.setAction(Some(sel!(formScale:)));
                }
                name(&slider, key, "");
                let value = NSTextField::labelWithString(&text(""), mtm);
                value.setTextColor(Some(&NSColor::secondaryLabelColor()));
                value.setAlignment(NSTextAlignment::Right);
                let ends = [small_label(mtm), small_label(mtm)];
                ends[1].setAlignment(NSTextAlignment::Right);
                Kind::Scale {
                    labels: Labels::new(mtm),
                    value,
                    slider,
                    ends,
                    stops: RefCell::new(Vec::new()),
                }
            }
            Control::Disclosure(_) => {
                // SAFETY: As above, with an NSButton sender.
                let button = || unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &text(""),
                        Some(host),
                        Some(sel!(formDisclose:)),
                        mtm,
                    )
                };
                let triangle = button();
                triangle.setButtonType(NSButtonType::PushOnPushOff);
                triangle.setBezelStyle(NSBezelStyle::Disclosure);
                name(&triangle, key, "");
                // The words beside the triangle work too, for the pointer.
                let title = button();
                title.setBordered(false);
                title.setTag(tag_of(key));
                title.setRefusesFirstResponder(true);
                title.setAccessibilityElement(false);
                title.setFont(Some(
                    &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
                ));
                Kind::Disclosure { triangle, title }
            }
            Control::Note { warning, button } => {
                let symbol = (*warning || button.is_some()).then(|| symbol(mtm, *warning));
                let button = button.as_ref().map(|_| {
                    // SAFETY: As above, with an NSButton sender.
                    let button = unsafe {
                        NSButton::buttonWithTitle_target_action(
                            &text(""),
                            Some(host),
                            Some(sel!(formPress:)),
                            mtm,
                        )
                    };
                    name(&button, key, "");
                    button
                });
                Kind::Note {
                    labels: Labels::new(mtm),
                    symbol,
                    warning: *warning,
                    button,
                }
            }
            Control::NewPassword(fields) => Kind::Password {
                labels: Labels::new(mtm),
                pane: host.password_pane(key, fields),
            },
            _ => return None,
        };
        Some(Self { key, kind })
    }

    /// Whether the row stands on a surface with the rows around it.
    pub(super) fn is_grouped(control: &Control) -> bool {
        !matches!(control, Control::Disclosure(_))
    }

    pub(super) fn is_disclosure(&self) -> bool {
        matches!(self.kind, Kind::Disclosure { .. })
    }

    pub(super) fn fits(&self, row: &Row) -> bool {
        self.key == row.key
            && match (&self.kind, &row.control) {
                (Kind::Radio { options, .. }, Control::Radio { options: new, .. }) => {
                    options.len() == new.len()
                }
                (Kind::Scale { .. }, Control::Scale { .. })
                | (Kind::Disclosure { .. }, Control::Disclosure(_))
                | (Kind::Password { .. }, Control::NewPassword(_)) => true,
                (
                    Kind::Note {
                        warning, button, ..
                    },
                    Control::Note {
                        warning: now,
                        button: title,
                    },
                ) => warning == now && button.is_some() == title.is_some(),
                _ => false,
            }
    }

    /// True when a text changed, which may move the views.
    pub(super) fn apply(&self, row: &Row) -> bool {
        match (&self.kind, &row.control) {
            (
                Kind::Radio { group, options },
                Control::Radio {
                    options: new,
                    selected,
                },
            ) => {
                group.setAccessibilityLabel(Some(&text(&row.label)));
                let mut moved = false;
                for (index, ((button, detail), option)) in options.iter().zip(new).enumerate() {
                    moved |= apply_option(button, detail, option, row.enabled);
                    let on = state(*selected == Some(index));
                    if button.state() != on {
                        button.setState(on);
                    }
                }
                moved
            }
            (
                Kind::Scale {
                    labels,
                    value,
                    slider,
                    ends,
                    stops,
                },
                Control::Scale {
                    stops: new,
                    selected,
                    ends: names,
                },
            ) => {
                let mut moved = labels.set(&row.label, &row.detail);
                if *stops.borrow() != *new {
                    stops.replace(new.clone());
                    slider.setNumberOfTickMarks(new.len() as isize);
                    slider.setMaxValue(new.len().saturating_sub(1) as f64);
                    moved = true;
                }
                let at = *selected as f64;
                if slider.doubleValue() != at {
                    slider.setDoubleValue(at);
                }
                slider.setEnabled(row.enabled);
                let current = new.get(*selected).map_or("", String::as_str);
                moved |= set_label(value, current);
                for (label, name) in ends.iter().zip(names) {
                    moved |= set_label(label, name);
                }
                slider.setAccessibilityLabel(Some(&text(&row.label)));
                slider.setAccessibilityValueDescription(Some(&text(current)));
                slider.setAccessibilityHelp(Some(&text(&row.detail)));
                moved
            }
            (Kind::Disclosure { triangle, title }, Control::Disclosure(open)) => {
                if triangle.state() != state(*open) {
                    triangle.setState(state(*open));
                }
                triangle.setAccessibilityLabel(Some(&text(&row.label)));
                let changed = title.title().to_string() != row.label;
                if changed {
                    title.setTitle(&text(&row.label));
                }
                changed
            }
            (Kind::Note { labels, button, .. }, Control::Note { button: title, .. }) => {
                let mut moved = labels.set(&row.label, &row.detail);
                if let (Some(button), Some(title)) = (button, title) {
                    if button.title().to_string() != *title {
                        button.setTitle(&text(title));
                        moved = true;
                    }
                    button.setEnabled(row.enabled);
                    button.setAccessibilityHelp(Some(&text(&row.label)));
                }
                moved
            }
            (Kind::Password { labels, pane }, Control::NewPassword(fields)) => {
                pane.apply(fields, row.enabled);
                labels.set(&row.label, &row.detail)
            }
            _ => false,
        }
    }

    pub(super) fn views(&self) -> Vec<Retained<NSView>> {
        match &self.kind {
            Kind::Radio { group, .. } => vec![group.clone()],
            Kind::Scale {
                labels,
                value,
                slider,
                ends,
                ..
            } => {
                let mut views = labels.views().to_vec();
                views.extend([view(value), view(slider), view(&ends[0]), view(&ends[1])]);
                views
            }
            Kind::Disclosure { triangle, title } => vec![view(triangle), view(title)],
            Kind::Note {
                labels,
                symbol,
                button,
                ..
            } => {
                let mut views = labels.views().to_vec();
                views.extend(symbol.iter().map(|symbol| view(symbol)));
                views.extend(button.iter().map(|button| view(button)));
                views
            }
            Kind::Password { labels, pane } => {
                let mut views = labels.views().to_vec();
                views.extend(pane.views());
                views
            }
        }
    }

    /// The views that take the keyboard.
    pub(super) fn stops(&self) -> Vec<Retained<NSView>> {
        match &self.kind {
            Kind::Radio { options, .. } => options.iter().map(|(button, _)| view(button)).collect(),
            Kind::Scale { slider, .. } => vec![view(slider)],
            Kind::Disclosure { triangle, .. } => vec![view(triangle)],
            Kind::Note { button, .. } => button.iter().map(|button| view(button)).collect(),
            Kind::Password { pane, .. } => pane.stops(),
        }
    }

    pub(super) fn password(&self) -> Option<&Rc<PasswordPane>> {
        match &self.kind {
            Kind::Password { pane, .. } => Some(pane),
            _ => None,
        }
    }

    /// The position of a radio button of this row.
    pub(super) fn option(&self, sender: &NSButton) -> Option<usize> {
        let Kind::Radio { options, .. } = &self.kind else {
            return None;
        };
        options
            .iter()
            .position(|(button, _)| std::ptr::eq::<NSButton>(&**button, sender))
    }

    /// Lay the row out from `top` down. Returns its height.
    pub(super) fn lay_out(&self, left: f64, top: f64, width: f64) -> f64 {
        let mut at = top + ROW_SPACE;
        match &self.kind {
            Kind::Radio { group, options } => {
                let height = lay_out_options(options, width);
                place(group, rect(left, at, width, height));
                at += height;
            }
            Kind::Scale {
                labels,
                value,
                slider,
                ends,
                ..
            } => {
                let half = (width / 2.0).floor();
                let height = text_size(value, 10_000.0).height;
                place(value, rect(left + width - half, at, half, height));
                at = labels.lay_out_title(left, at, half) + 6.0;
                let height = slider.intrinsicContentSize().height;
                place(slider, rect(left, at, width, height));
                at += height + 2.0;
                let height = text_size(&ends[0], half).height;
                place(&ends[0], rect(left, at, half, height));
                place(&ends[1], rect(left + width - half, at, half, height));
                // The explanation stands under the slider.
                at = labels.lay_out_detail(left, at + height + 6.0, width);
            }
            Kind::Disclosure { triangle, title } => {
                let size = triangle.intrinsicContentSize();
                let words = title.intrinsicContentSize();
                let height = size.height.max(words.height).ceil();
                let middle = |inner: f64| top + ((height - inner) / 2.0).round();
                place(
                    triangle,
                    rect(left, middle(size.height), size.width, size.height),
                );
                let x = left + size.width + 4.0;
                place(
                    title,
                    rect(x, middle(words.height), words.width, words.height),
                );
                return height;
            }
            Kind::Note {
                labels,
                symbol,
                button,
                ..
            } => {
                let indent = if symbol.is_some() {
                    SYMBOL + BESIDE_SYMBOL
                } else {
                    0.0
                };
                let size = button.as_ref().map(|button| {
                    let size = button.intrinsicContentSize();
                    let most = (width * BUTTON_SHARE).floor();
                    NSSize::new(size.width.ceil().min(most), size.height)
                });
                let taken = size.map_or(0.0, |size| size.width + BESIDE_BUTTON);
                let room = width - indent - taken;
                let texts = labels.height(room);
                let height = texts
                    .max(size.map_or(0.0, |size| size.height))
                    .max(symbol.as_ref().map_or(0.0, |_| SYMBOL));
                let middle = |inner: f64| at + ((height - inner) / 2.0).round();
                labels.lay_out(left + indent, middle(texts), room);
                if let Some(symbol) = symbol {
                    symbol.setFrame(rect(left, middle(SYMBOL), SYMBOL, SYMBOL));
                }
                if let (Some(button), Some(size)) = (button, size) {
                    let x = left + width - size.width;
                    place(
                        button,
                        rect(x, middle(size.height), size.width, size.height),
                    );
                }
                at += height;
            }
            Kind::Password { labels, pane } => {
                let fields = (width * FIELDS_SHARE).floor();
                let height = pane.lay_out(left + width - fields, at, fields);
                let beside = width - fields - BESIDE_BUTTON;
                // The label stands on the line of the first field.
                let texts = labels.lay_out(left, at + 3.0, beside) - at;
                at += height.max(texts);
            }
        }
        (at + ROW_SPACE - top).ceil()
    }
}

fn symbol(mtm: MainThreadMarker, warning: bool) -> Retained<NSImageView> {
    let (name, said) = if warning {
        ("exclamationmark.triangle.fill", "Warning")
    } else {
        ("info.circle", "Note")
    };
    let image =
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&text(name), Some(&text(said)))
            .unwrap_or_default();
    let symbol = NSImageView::imageViewWithImage(&image, mtm);
    let color = if warning {
        NSColor::systemYellowColor()
    } else {
        NSColor::secondaryLabelColor()
    };
    symbol.setContentTintColor(Some(&color));
    symbol
}

fn apply_option(
    button: &NSButton,
    detail: &NSTextField,
    option: &RadioOption,
    enabled: bool,
) -> bool {
    let enabled = enabled && option.enabled;
    let mut moved = false;
    if button.title().to_string() != option.title {
        button.setTitle(&text(&option.title));
        moved = true;
    }
    moved |= set_label(detail, &option.detail);
    detail.setHidden(option.detail.is_empty());
    if button.isEnabled() != enabled {
        button.setEnabled(enabled);
    }
    let color = if enabled {
        NSColor::secondaryLabelColor()
    } else {
        NSColor::disabledControlTextColor()
    };
    detail.setTextColor(Some(&color));
    button.setAccessibilityHelp(Some(&text(&option.detail)));
    moved
}

/// Put the radio buttons and their lines under each other. Returns the
/// height of all.
fn lay_out_options(options: &[(Retained<NSButton>, Retained<NSTextField>)], width: f64) -> f64 {
    let mut places = Vec::new();
    let mut at = 0.0;
    for (index, (button, detail)) in options.iter().enumerate() {
        if index > 0 {
            at += BETWEEN_OPTIONS;
        }
        let size = button.intrinsicContentSize();
        let wide = size.width.ceil().min(width);
        places.push((view(button), rect(0.0, at, wide, size.height)));
        at += size.height;
        if !detail.isHidden() {
            at += UNDER_OPTION;
            let room = width - RADIO_TEXT;
            let height = text_size(detail, room).height;
            places.push((view(detail), rect(RADIO_TEXT, at, room, height)));
            at += height;
        }
    }
    // The view that holds them counts from its bottom.
    for (view, mut frame) in places {
        frame.origin.y = at - frame.origin.y - frame.size.height;
        place(&view, frame);
    }
    at
}
