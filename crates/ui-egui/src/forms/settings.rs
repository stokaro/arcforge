//! The pages of Settings and what their controls change (#142).
//!
//! A page is a task of the user. It shows only what this build can do, and
//! every row has one line that says what the choice changes.

pub(super) mod icons;

use std::sync::Arc;

use arcforge_core::EditionFeature;
use arcforge_core::activity::ActivityRetention;
use arcforge_core::archive::{FilenameChoice, FilenameEncoding};
use arcforge_core::jobs::JobConcurrency;
use arcforge_core::settings::{
    self as stored, Appearance, AppleDoublePolicy, DesktopToolbar, FavoritePlace,
    MAX_FAVORITE_PLACES, SizeUnits, ToolbarItem, ToolbarLabels, ZipWriteProfile,
};
use arcforge_form::{Column, Control, Form, FormEvent, Page, Row, Table, TableButton, TableRow};

use super::{FormWindow, formats, presets, saved_filters, table_key};
use crate::columns::{Column as ListColumn, ColumnOrder};
use crate::new_archive::platform_case;
use crate::preferences::{self, Change};
use crate::row_menu::MenuCommand;
use crate::{ArchiveWorkspace, WorkspaceCommand, appearance, native_path};

/// A page of the window, in its order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SettingsPage {
    #[default]
    General,
    /// Windows and Linux: the toolbar ArcForge draws. The macOS toolbar is
    /// customized in its own sheet.
    Toolbar,
    /// The columns of the archive list, for which a heading has a menu and
    /// can be dragged, but no Tab stop.
    Columns,
    Extracting,
    Saving,
    Opening,
    Formats,
    Places,
    /// The saved filters (#47).
    Filters,
    /// The saved presets (#48).
    Presets,
    /// Only where a store for passwords is installed.
    Passwords,
    Advanced,
}

impl SettingsPage {
    pub(crate) const ALL: [Self; 12] = [
        Self::General,
        Self::Toolbar,
        Self::Columns,
        Self::Extracting,
        Self::Saving,
        Self::Opening,
        Self::Formats,
        Self::Places,
        Self::Filters,
        Self::Presets,
        Self::Passwords,
        Self::Advanced,
    ];
}

/// The rows' keys. An event names its row by key, so a page may change
/// between the event and its handling.
mod key {
    pub const APPEARANCE: u16 = 1;
    pub const HIDDEN_FILES: u16 = 2;
    pub const EVERY_VOLUME: u16 = 3;
    pub const SIZE_UNITS: u16 = 4;
    pub const RELATIVE_DATES: u16 = 5;
    pub const NEWER_SCHEMA: u16 = 6;
    #[cfg(target_os = "macos")]
    pub const SYSTEM_PREVIEW: u16 = 7;
    #[cfg(target_os = "macos")]
    pub const FOLDERS_IN_FINDER: u16 = 8;
    #[cfg(target_os = "macos")]
    pub const REVEAL_SETTINGS: u16 = 9;
    pub const TOOLBAR_VISIBLE: u16 = 10;
    pub const TOOLBAR_LABELS: u16 = 11;
    pub const TOOLBAR_ITEMS: u16 = 12;
    pub const COLUMNS: u16 = 15;
    pub const COLUMN_WIDTHS: u16 = 16;
    pub const DOWNLOAD_MARK: u16 = 20;
    pub const MAC_METADATA: u16 = 21;
    pub const EXTRACTION_OPTIONS: u16 = 22;
    pub const NEW_ARCHIVE_STEPS: u16 = 84;
    pub const WRITE_LIMITS: u16 = 30;
    pub const ENCODING: u16 = 40;
    pub const ENCODING_RECOVERY: u16 = 41;
    pub const ENCODING_REVIEW: u16 = 42;
    pub const NOT_ARCHIVES: u16 = 43;
    pub const EDITORS: u16 = 44;
    pub const FORMATS: u16 = 50;
    pub const EXPLORER_ICONS: u16 = 51;
    pub const PLACES: u16 = 60;
    pub const PLACE_NAME: u16 = 61;
    pub const FORGET_PASSWORDS: u16 = 70;
    pub const RETENTION: u16 = 80;
    pub const SHOW_ACTIVITY: u16 = 81;
    pub const RESET: u16 = 82;
    pub const CONCURRENCY: u16 = 83;
    // 90 and 91 are on the Filters page, 100 and 101 on the Presets page.
}

/// The tables' buttons.
mod button {
    pub const UP: u16 = 1;
    pub const DOWN: u16 = 2;
    pub const DEFAULTS: u16 = 3;
    pub const ADD: u16 = 4;
    pub const REMOVE: u16 = 5;
    pub const REMOVE_ALL: u16 = 6;
}

pub(super) struct State {
    pub(super) page: SettingsPage,
    /// The filename encoding chosen for the open archive and not reviewed
    /// yet, with the document it is for.
    encoding: Option<(u64, FilenameChoice)>,
    toolbar_item: ToolbarItem,
    column: ListColumn,
    editor: Option<u32>,
    place: Option<u32>,
    pub(super) formats: formats::State,
    pub(super) filters: saved_filters::State,
    pub(super) presets: presets::State,
}

fn place_key(place: &FavoritePlace) -> u32 {
    table_key(place.path.as_os_str().as_encoded_bytes().iter().copied())
}

impl State {
    pub(super) fn new(page: SettingsPage) -> Self {
        Self {
            page,
            encoding: None,
            toolbar_item: ToolbarItem::Files,
            column: ListColumn::Name,
            editor: None,
            place: None,
            formats: formats::State::default(),
            filters: saved_filters::State::default(),
            presets: presets::State::default(),
        }
    }
}

pub(crate) fn row(key: u16, label: &str, detail: impl Into<String>, control: Control) -> Row {
    Row {
        key,
        label: label.into(),
        detail: detail.into(),
        keywords: &[],
        icon_choices: None,
        enabled: true,
        control,
    }
}

pub(super) fn choice<T: PartialEq>(
    options: &[T],
    current: &T,
    label: impl Fn(&T) -> String,
) -> Control {
    Control::Choice {
        options: options.iter().map(label).collect(),
        selected: options
            .iter()
            .position(|option| option == current)
            .unwrap_or(0),
    }
}

pub(crate) fn press(title: &str) -> Control {
    Control::Button {
        title: platform_case(title),
    }
}

pub(crate) fn table_button(key: u16, title: &str, enabled: bool) -> TableButton {
    TableButton {
        key,
        title: platform_case(title),
        enabled,
    }
}

pub(crate) fn column(title: &str, width: u8) -> Column {
    Column {
        title: platform_case(title),
        width,
        ..Column::default()
    }
}

const TOOLBAR_LABELS: [(ToolbarLabels, &str); 4] = [
    (ToolbarLabels::Automatic, "Automatic"),
    (ToolbarLabels::Icons, "Icons only"),
    (ToolbarLabels::IconsAndText, "Icons and text"),
    (ToolbarLabels::Text, "Text only"),
];

fn units_label(units: &SizeUnits) -> String {
    match units {
        SizeUnits::Binary => "KiB, MiB, GiB (1 KiB is 1,024 bytes)",
        SizeUnits::Decimal => "KB, MB, GB (1 KB is 1,000 bytes)",
    }
    .into()
}

fn retention_label(retention: &ActivityRetention) -> String {
    match retention {
        ActivityRetention::Session => "Until ArcForge quits",
        ActivityRetention::Last100 => "The last 100 operations",
        ActivityRetention::Last1000 => "The last 1,000 operations",
    }
    .into()
}

/// The choices of the encoding row: Automatic, then every encoding.
fn encodings() -> impl Iterator<Item = Option<FilenameEncoding>> {
    std::iter::once(None).chain(FilenameEncoding::ALL.iter().copied().map(Some))
}

/// The application of a stored choice, whose ID is a path on macOS and
/// Linux and the handler's name on Windows.
fn application_name(id: &str) -> String {
    let name = id
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(id);
    [".app", ".desktop", ".exe"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name)
        .to_owned()
}

impl ArchiveWorkspace {
    pub(crate) fn settings_pages(&self) -> Vec<SettingsPage> {
        SettingsPage::ALL
            .into_iter()
            .filter(|page| match page {
                SettingsPage::Toolbar => !cfg!(target_os = "macos"),
                SettingsPage::Passwords => {
                    self.has(EditionFeature::Passwords) && self.credential_store().is_some()
                }
                // ZIP write limits are the page's only setting.
                SettingsPage::Saving => self.has(EditionFeature::Creating),
                SettingsPage::Filters | SettingsPage::Presets => {
                    self.has(EditionFeature::Automation)
                }
                _ => true,
            })
            .collect()
    }

    pub(super) fn settings_form(&mut self, context: &egui::Context) -> Option<Form> {
        // Taken for the frame: a page reads the state and the workspace.
        let mut state = self.forms.settings.take()?;
        let pages = self.settings_pages();
        let built = pages
            .iter()
            .map(|page| self.settings_page(*page, &mut state, context))
            .collect();
        let page = pages
            .iter()
            .position(|page| *page == state.page)
            .unwrap_or(0);
        self.forms.settings = Some(state);
        Some(Form {
            title: if cfg!(target_os = "macos") {
                "Settings".into()
            } else {
                "ArcForge Settings".into()
            },
            pages: built,
            page,
            search_hint: if cfg!(windows) {
                "Find a setting".into()
            } else {
                "Search".into()
            },
            accept: None,
            ..Form::default()
        })
    }

    fn settings_page(
        &mut self,
        page: SettingsPage,
        state: &mut State,
        context: &egui::Context,
    ) -> Page {
        let (title, symbol, rows) = match page {
            SettingsPage::General => ("General", "gearshape", self.general_rows()),
            SettingsPage::Toolbar => ("Toolbar", "menubar.rectangle", self.toolbar_rows(state)),
            SettingsPage::Columns => ("Columns", "tablecells", self.column_rows(state)),
            SettingsPage::Extracting => (
                "Extracting",
                "square.and.arrow.down",
                self.extracting_rows(),
            ),
            SettingsPage::Saving => (
                "Creating and Saving",
                "square.and.arrow.up",
                self.saving_rows(),
            ),
            SettingsPage::Opening => ("Opening Files", "doc", self.opening_rows(state)),
            SettingsPage::Formats => ("Formats", "doc.zipper", {
                let mut rows = Vec::new();
                if let Some(picker) = self.archive_icon_picker() {
                    rows.push(self.forms.icons.row(picker, context));
                }
                rows.push(self.formats_row(key::FORMATS, &mut state.formats, context));
                rows
            }),
            SettingsPage::Places => ("Places", "folder", self.places_rows(state)),
            SettingsPage::Filters => (
                "Filters",
                "line.3.horizontal.decrease.circle",
                self.saved_filter_rows(&state.filters),
            ),
            SettingsPage::Presets => (
                "Presets",
                "slider.horizontal.3",
                self.preset_rows(&state.presets),
            ),
            SettingsPage::Passwords => ("Passwords", "key", self.password_rows()),
            SettingsPage::Advanced => ("Advanced", "gearshape.2", self.advanced_rows()),
        };
        Page {
            title: platform_case(title),
            symbol,
            rows,
            ..Page::default()
        }
    }

    fn general_rows(&self) -> Vec<Row> {
        let mut rows = vec![
            Row {
                keywords: &["theme", "night"],
                ..row(
                    key::APPEARANCE,
                    "Appearance",
                    "ArcForge can stay light or dark, whatever the system shows.",
                    choice(&Appearance::ALL, &self.appearance, |choice| {
                        appearance::label(*choice).into()
                    }),
                )
            },
            Row {
                keywords: &["bytes", "KB", "MB", "decimal", "binary"],
                ..row(
                    key::SIZE_UNITS,
                    "File sizes",
                    "How lists, reports and progress write a size.",
                    choice(&SizeUnits::ALL, &self.size_units, units_label),
                )
            },
            Row {
                keywords: &["time", "today", "yesterday"],
                ..row(
                    key::RELATIVE_DATES,
                    "Use relative dates",
                    "The list writes Today and Yesterday. The Inspector keeps the full date.",
                    Control::Toggle(self.relative_dates),
                )
            },
            Row {
                keywords: &["invisible", "dot"],
                ..row(
                    key::HIDDEN_FILES,
                    "Show hidden items in Files",
                    if cfg!(target_os = "macos") {
                        "Also shows dot files, hidden folders and __MACOSX in archives."
                    } else {
                        "Lists the files and folders that the system hides."
                    },
                    Control::Toggle(self.show_hidden_files),
                )
            },
            Row {
                keywords: &["multi-volume", "split", "part"],
                ..row(
                    key::EVERY_VOLUME,
                    "List every volume of a set",
                    "Files otherwise lists only the first volume, which opens the whole archive.",
                    Control::Toggle(self.list_every_volume),
                )
            },
        ];
        #[cfg(target_os = "macos")]
        rows.push(Row {
            keywords: &["Quick Look", "image"],
            ..row(
                key::SYSTEM_PREVIEW,
                "Use system viewer for previews",
                "Use Quick Look for supported images and documents inside the ArcForge preview window. Turn off to use the built-in viewer.",
                Control::Toggle(self.use_system_viewer_for_previews()),
            )
        });
        #[cfg(target_os = "macos")]
        if self.archive_folders.installed() {
            rows.push(Row {
                keywords: &["double-click", "mount", "volume", "eject"],
                ..row(
                    key::FOLDERS_IN_FINDER,
                    "Show archives from Finder as folders",
                    "An archive you open in Finder with ArcForge also opens there as a read-only folder. This does not change which app opens your archives.",
                    Control::Toggle(self.stored.opens_archives_as_folders()),
                )
            });
        }
        if self.settings_from_newer_version {
            rows.insert(
                0,
                row(
                    key::NEWER_SCHEMA,
                    preferences::NEWER_SETTINGS_NOTICE,
                    "",
                    Control::Heading,
                ),
            );
        }
        #[cfg(target_os = "macos")]
        if self.settings_read_only() {
            let (label, detail) = if self.settings_recovery.is_some() {
                (
                    "ArcForge couldn’t read settings.json",
                    "Your file is untouched. Changes last until you quit. Activity stays in this session.",
                )
            } else {
                (
                    "Settings file",
                    "This version of ArcForge will leave the original file untouched.",
                )
            };
            rows.insert(
                usize::from(self.settings_from_newer_version),
                Row {
                    enabled: self.help_item_enabled(crate::HelpItem::RevealSettings),
                    keywords: &["preferences", "settings.json", "recovery"],
                    ..row(
                        key::REVEAL_SETTINGS,
                        label,
                        detail,
                        press("Show Settings File in Finder"),
                    )
                },
            );
        }
        rows
    }

    fn toolbar_rows(&self, state: &State) -> Vec<Row> {
        let layout = self.desktop_toolbar_layout;
        let names = self.desktop_toolbar_names();
        let selected = layout
            .items()
            .iter()
            .position(|(item, _)| *item == state.toolbar_item);
        let last = layout.items().len() - 1;
        vec![
            row(
                key::TOOLBAR_VISIBLE,
                "Show the toolbar",
                "Every command stays in the menus.",
                Control::Toggle(self.show_desktop_toolbar),
            ),
            Row {
                keywords: &["text", "icons"],
                ..row(
                    key::TOOLBAR_LABELS,
                    "Button labels",
                    "Automatic hides the text in a narrow window.",
                    choice(
                        &TOOLBAR_LABELS.map(|(labels, _)| labels),
                        &layout.labels,
                        |labels| {
                            TOOLBAR_LABELS
                                .iter()
                                .find(|(candidate, _)| candidate == labels)
                                .map_or("", |(_, title)| title)
                                .into()
                        },
                    ),
                )
            },
            Row {
                keywords: &["order", "customize"],
                ..row(
                    key::TOOLBAR_ITEMS,
                    "Buttons",
                    "Choose which commands the toolbar has, and their order.",
                    Control::Table(Table {
                        columns: vec![column("", 100)],
                        rows: layout
                            .items()
                            .iter()
                            .map(|&(item, visible)| {
                                let key = toolbar_key(item);
                                TableRow {
                                    key: key as u32,
                                    cells: vec![names[key].into()],
                                    checked: visible,
                                    enabled: true,
                                    ..TableRow::default()
                                }
                            })
                            .collect(),
                        selected,
                        checkable: true,
                        buttons: vec![
                            table_button(
                                button::UP,
                                "Move Up",
                                selected.is_some_and(|index| index > 0),
                            ),
                            table_button(
                                button::DOWN,
                                "Move Down",
                                selected.is_some_and(|index| index < last),
                            ),
                            table_button(
                                button::DEFAULTS,
                                "Restore Defaults",
                                layout != DesktopToolbar::default(),
                            ),
                        ],
                        ..Table::default()
                    }),
                )
            },
        ]
    }

    fn column_rows(&self, state: &State) -> Vec<Row> {
        let columns = self.column_order.all();
        let selected = columns.iter().position(|column| *column == state.column);
        vec![
            Row {
                keywords: &["order", "list", "outline", "hide"],
                ..row(
                    key::COLUMNS,
                    "Columns of the archive list",
                    "The order is from left to right. Name is always the first.",
                    Control::Table(Table {
                        columns: vec![column("", 100)],
                        rows: columns
                            .iter()
                            .map(|column| TableRow {
                                key: *column as u32,
                                cells: vec![platform_case(column.title())],
                                checked: self.column_mask & column.bit() != 0,
                                enabled: *column != ListColumn::Name,
                                ..TableRow::default()
                            })
                            .collect(),
                        selected,
                        checkable: true,
                        buttons: vec![
                            table_button(
                                button::UP,
                                "Move Up",
                                selected.is_some_and(|index| index > 1),
                            ),
                            table_button(
                                button::DOWN,
                                "Move Down",
                                selected
                                    .is_some_and(|index| index > 0 && index + 1 < columns.len()),
                            ),
                            table_button(
                                button::DEFAULTS,
                                "Restore Defaults",
                                self.column_order != ColumnOrder::default()
                                    || self.column_mask != ListColumn::initial_mask(),
                            ),
                        ],
                        ..Table::default()
                    }),
                )
            },
            Row {
                keywords: &["auto size", "width"],
                ..row(
                    key::COLUMN_WIDTHS,
                    "Fit the columns to their contents",
                    "Off keeps the widths you set by dragging the dividers.",
                    Control::Toggle(self.auto_size_columns),
                )
            },
        ]
    }

    fn extracting_rows(&self) -> Vec<Row> {
        vec![
            #[cfg(target_os = "macos")]
            Row {
                keywords: &["expanded", "compact", "more options", "sheet"],
                ..row(
                    key::EXTRACTION_OPTIONS,
                    "Open Extract with all options",
                    "Show More Options when a new extraction starts.",
                    Control::Toggle(self.stored.extraction_options()),
                )
            },
            #[cfg(not(target_os = "macos"))]
            row(
                key::EXTRACTION_OPTIONS,
                "Show more options when extracting",
                "Start each extraction with the file and folder rules visible.",
                Control::Toggle(self.stored.extraction_options()),
            ),
            Row {
                keywords: &["quarantine", "mark of the web", "internet", "security"],
                ..row(
                    key::DOWNLOAD_MARK,
                    "Leave out the download mark",
                    "Files from a downloaded archive then open without the system’s warning. \
                     Use it only for archives you trust.",
                    Control::Toggle(self.leave_out_download_mark),
                )
            },
            Row {
                keywords: &["AppleDouble", "__MACOSX", "resource fork", "._"],
                ..row(
                    key::MAC_METADATA,
                    "macOS metadata in archives",
                    "What Extract does with the ._ files that a Mac adds to an archive.",
                    choice(
                        AppleDoublePolicy::AVAILABLE,
                        &self.apple_double_policy,
                        |policy| preferences::mac_metadata_policy_name(*policy),
                    ),
                )
            },
        ]
    }

    fn saving_rows(&self) -> Vec<Row> {
        vec![
            row(
                key::NEW_ARCHIVE_STEPS,
                &format!("Open {} with all options", platform_case("New Archive")),
                "Start on the Files page each time you make an archive.",
                Control::Toggle(self.stored.new_archive_steps()),
            ),
            Row {
                keywords: &["size", "maximum", "time"],
                ..row(
                    key::WRITE_LIMITS,
                    "ZIP write limits",
                    format!(
                        "{}, Add and Save stop when a ZIP would pass the limit.",
                        platform_case("New Archive")
                    ),
                    choice(&ZipWriteProfile::ALL, &self.zip_write_profile, |profile| {
                        preferences::write_profile_summary(*profile)
                    }),
                )
            },
        ]
    }

    fn opening_rows(&self, state: &State) -> Vec<Row> {
        let can_choose = self.toolbar_state().can_filename_encoding;
        let chosen = self.settings_encoding(state);
        let editors: Vec<TableRow> = self
            .preferred_editors
            .iter()
            .map(|(extension, id)| TableRow {
                key: table_key(extension.bytes()),
                cells: vec![format!(".{extension}"), application_name(id)],
                detail: id.clone(),
                enabled: true,
                ..TableRow::default()
            })
            .collect();
        let selected = state
            .editor
            .and_then(|editor| editors.iter().position(|row| row.key == editor));
        vec![
            Row {
                enabled: can_choose,
                keywords: &["charset", "legacy", "fallback", "codepage"],
                ..row(
                    key::ENCODING,
                    "Filename encoding",
                    if can_choose {
                        "For names in the open archive that do not say how they are encoded."
                    } else {
                        "Open an archive with such names to choose how they are read."
                    },
                    Control::Choice {
                        options: encodings()
                            .map(|encoding| {
                                encoding
                                    .map_or(crate::AUTOMATIC_ENCODING, FilenameEncoding::label)
                                    .into()
                            })
                            .collect(),
                        selected: encodings()
                            .position(|encoding| encoding == chosen.encoding)
                            .unwrap_or(0),
                    },
                )
            },
            Row {
                enabled: can_choose && chosen.encoding.is_some(),
                keywords: &["recovery"],
                ..row(
                    key::ENCODING_RECOVERY,
                    "Use it even when the archive names another encoding",
                    "For an archive whose own information about its names is wrong.",
                    Control::Toggle(chosen.recovery),
                )
            },
            Row {
                enabled: can_choose,
                ..row(
                    key::ENCODING_REVIEW,
                    "Names in this encoding",
                    "Shows the names before ArcForge uses them. The archive is not changed.",
                    press("Review…"),
                )
            },
            Row {
                keywords: &["office", "docx", "treat as archive", "extension"],
                ..row(
                    key::NOT_ARCHIVES,
                    "Not archives",
                    format!(
                        "Opens these files as documents, though they are archives inside. \
                         {} still shows their contents.",
                        platform_case("Open as Archive")
                    ),
                    Control::Text {
                        value: self.not_archives.join(", "),
                        hint: "docx, xlsx".into(),
                        live: false,
                    },
                )
            },
            Row {
                keywords: &["application", "always open with"],
                ..row(
                    key::EDITORS,
                    "Applications you chose",
                    format!(
                        "Open uses the application you chose for a type in {}.",
                        platform_case("Open With")
                    ),
                    Control::Table(Table {
                        columns: vec![column("Type", 30), column("Application", 70)],
                        buttons: vec![
                            table_button(button::REMOVE, "Remove", selected.is_some()),
                            table_button(button::REMOVE_ALL, "Remove All", !editors.is_empty()),
                        ],
                        rows: editors,
                        selected,
                        empty: "No application is chosen for a type.".into(),
                        ..Table::default()
                    }),
                )
            },
        ]
    }

    /// The draft of the encoding rows, or what the document uses.
    fn settings_encoding(&self, state: &State) -> FilenameChoice {
        match state.encoding {
            Some((generation, choice)) if generation == self.generation => choice,
            _ => self.policy.archive,
        }
    }

    /// The folder a row of the list stands for. The Files pane can change
    /// the folders while Settings is open.
    fn place_index(&self, key: Option<u32>) -> Option<usize> {
        let key = key?;
        self.favorite_places
            .iter()
            .position(|place| place_key(place) == key)
    }

    fn places_rows(&self, state: &State) -> Vec<Row> {
        let places = &self.favorite_places;
        let selected = self.place_index(state.place);
        vec![
            Row {
                keywords: &["favorites", "sidebar", "pin", "move"],
                ..row(
                    key::PLACES,
                    "Folders in Files",
                    "The folders you added to the Files pane and the Move menu, after the system’s own.",
                    Control::Table(Table {
                        columns: vec![column("Name", 35), column("Folder", 65)],
                        rows: places
                            .iter()
                            .map(|place| TableRow {
                                key: place_key(place),
                                cells: vec![place.label.clone(), native_path::display(&place.path)],
                                enabled: true,
                                ..TableRow::default()
                            })
                            .collect(),
                        selected,
                        buttons: vec![
                            table_button(
                                button::ADD,
                                "Add…",
                                self.filesystem.is_some() && places.len() < MAX_FAVORITE_PLACES,
                            ),
                            table_button(button::REMOVE, "Remove", selected.is_some()),
                            table_button(
                                button::UP,
                                "Move Up",
                                selected.is_some_and(|index| index > 0),
                            ),
                            table_button(
                                button::DOWN,
                                "Move Down",
                                selected.is_some_and(|index| index + 1 < places.len()),
                            ),
                        ],
                        empty: "You have not added a folder.".into(),
                        ..Table::default()
                    }),
                )
            },
            Row {
                enabled: selected.is_some(),
                keywords: &["rename", "label"],
                ..row(
                    key::PLACE_NAME,
                    "Name in Files",
                    "Names the selected folder in ArcForge only.",
                    Control::Text {
                        value: selected
                            .map(|index| places[index].label.clone())
                            .unwrap_or_default(),
                        hint: String::new(),
                        live: false,
                    },
                )
            },
        ]
    }

    fn password_rows(&self) -> Vec<Row> {
        let store = self.credential_store().map_or("", |store| store.name());
        vec![Row {
            enabled: self.can_forget_all_passwords(),
            keywords: &["keychain", "keyring", "credential", "remember"],
            ..row(
                key::FORGET_PASSWORDS,
                "Remembered passwords",
                format!("ArcForge keeps a password in {store} only when you ask it to."),
                press("Forget All…"),
            )
        }]
    }

    fn advanced_rows(&self) -> Vec<Row> {
        vec![
            Row {
                keywords: &["workers", "queue", "parallel", "jobs", "limit"],
                ..row(
                    key::CONCURRENCY,
                    "Concurrent operations",
                    "Per window. A lower limit lets running operations finish.",
                    choice(
                        &JobConcurrency::ALL,
                        &self.operations.concurrency,
                        |value| {
                            value
                                .fixed()
                                .map_or_else(|| "Automatic".into(), |limit| limit.to_string())
                        },
                    ),
                )
            },
            Row {
                keywords: &["log", "history", "transcript"],
                enabled: self.settings_recovery.is_none()
                    || !(cfg!(target_os = "macos") || self.windows_workspace),
                ..row(
                    key::RETENTION,
                    "Keep the activity log",
                    "The log has what each operation did. It never has a password.",
                    choice(
                        &ActivityRetention::ALL,
                        &self.activity.retention(),
                        retention_label,
                    ),
                )
            },
            Row {
                keywords: &["log", "history"],
                ..row(
                    key::SHOW_ACTIVITY,
                    "Activity",
                    "Lists the operations with their reports.",
                    press("Show Activity"),
                )
            },
            Row {
                enabled: !self.file_job_active()
                    && !self.edit_pending
                    && self.can_reset_preferences()
                    && !(cfg!(target_os = "macos")
                        && (self.settings_read_only() || self.reset_settings_dialog.is_some())),
                keywords: &["restore", "defaults"],
                ..row(
                    key::RESET,
                    "Settings",
                    if cfg!(target_os = "macos") && self.settings_read_only() {
                        "Reset is unavailable because ArcForge cannot safely replace this settings file."
                    } else if cfg!(target_os = "macos") && self.has(EditionFeature::Automation) {
                        "Restores preferences, panes and favorite folders. Removes saved filters and keeps presets and passwords."
                    } else if self.has(EditionFeature::Automation) {
                        "Returns every choice, the panes and the folders in Files to their defaults, and removes the saved filters and presets."
                    } else {
                        "Returns every choice, the panes and the folders in Files to their defaults."
                    },
                    press("Reset Settings…"),
                )
            },
        ]
    }

    pub(super) fn apply_settings_event(&mut self, event: FormEvent, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if self.reset_settings_dialog.is_some() {
            return;
        }
        match event {
            FormEvent::Page(index) => {
                if let Some(page) = self.settings_pages().get(index).copied()
                    && let Some(state) = &mut self.forms.settings
                {
                    state.page = page;
                }
            }
            FormEvent::Toggle { row, on } => self.toggle_setting(row, on, context),
            FormEvent::Choose { row, option } => self.choose_setting(row, option, context),
            FormEvent::Edit { row, text } => self.edit_setting(row, &text, context),
            FormEvent::Press { row } => self.press_setting(row, context),
            FormEvent::Select { row, item } => self.select_setting(row, item),
            FormEvent::Check {
                row: key::TOOLBAR_ITEMS,
                item,
                on,
            } => {
                if let Some(item) = toolbar_item(item) {
                    let mut layout = self.desktop_toolbar_layout;
                    layout.set_visible(item, on);
                    self.update_desktop_toolbar(layout, context);
                }
            }
            FormEvent::Check {
                row: key::COLUMNS,
                item,
                on,
            } => {
                if let Some(column) = list_column(Some(item))
                    && column != ListColumn::Name
                    && (self.column_mask & column.bit() != 0) != on
                {
                    self.column_mask ^= column.bit();
                    self.save_archive_columns(context);
                }
            }
            FormEvent::Filter {
                row: key::FORMATS,
                filter,
            } => {
                if let Some(state) = &mut self.forms.settings {
                    state.formats.filter(filter);
                }
            }
            FormEvent::Sort {
                row: key::FORMATS,
                order,
            } => {
                if let Some(state) = &mut self.forms.settings {
                    state.formats.sort(order);
                }
            }
            FormEvent::Search {
                row: key::FORMATS,
                text,
            } => {
                if let Some(state) = &mut self.forms.settings {
                    state.formats.search(text);
                }
            }
            FormEvent::Filter {
                row: presets::LIST,
                filter,
            } => {
                if let Some(state) = &mut self.forms.settings {
                    state.presets.filter(filter);
                }
            }
            FormEvent::TableButton { row, button, item } => {
                self.select_setting(row, item);
                self.press_table_button(row, button, item, context);
            }
            _ => {}
        }
    }

    fn toggle_setting(&mut self, row: u16, on: bool, context: &egui::Context) {
        match row {
            // Not through `dispatch_command`, which waits while Settings
            // holds the archive window.
            key::HIDDEN_FILES => self.change_hidden_files_shown(on, context),
            #[cfg(target_os = "macos")]
            key::SYSTEM_PREVIEW if on != self.use_system_viewer_for_previews() => {
                self.save_setting(Change::UseSystemViewerForPreviews(on), context);
            }
            #[cfg(target_os = "macos")]
            key::FOLDERS_IN_FINDER => {
                self.save_setting(Change::OpenArchivesAsFolders(on), context);
            }
            key::EXTRACTION_OPTIONS => self.save_setting(Change::ExtractionOptions(on), context),
            key::NEW_ARCHIVE_STEPS => self.save_setting(Change::NewArchiveSteps(on), context),
            key::EVERY_VOLUME => {
                self.set_every_volume_listed(on);
                self.save_setting(Change::ListEveryVolume(on), context);
            }
            key::RELATIVE_DATES => self.change_display(self.size_units, on, context),
            key::TOOLBAR_VISIBLE => self.change_toolbar_shown(on, context),
            key::COLUMN_WIDTHS => self.set_auto_size_columns(on, context),
            key::DOWNLOAD_MARK => {
                self.leave_out_download_mark = on;
                self.save_setting(Change::LeaveOutDownloadMark(on), context);
            }
            key::ENCODING_RECOVERY => self.draft_encoding(|choice| choice.recovery = on),
            _ => {}
        }
    }

    fn choose_setting(&mut self, row: u16, option: usize, context: &egui::Context) {
        match row {
            key::EXPLORER_ICONS => {
                if self.forms.settings.is_some()
                    && let Some(picker) = self.archive_icon_picker()
                {
                    self.forms.icons.choose(picker, option, context);
                }
            }
            key::APPEARANCE => {
                if let Some(choice) = Appearance::ALL.get(option) {
                    self.set_appearance(*choice, context);
                }
            }
            key::SIZE_UNITS => {
                if let Some(units) = SizeUnits::ALL.get(option) {
                    self.change_display(*units, self.relative_dates, context);
                }
            }
            key::TOOLBAR_LABELS => {
                if let Some((labels, _)) = TOOLBAR_LABELS.get(option) {
                    let mut layout = self.desktop_toolbar_layout;
                    layout.labels = *labels;
                    self.update_desktop_toolbar(layout, context);
                }
            }
            key::MAC_METADATA => {
                if let Some(policy) = AppleDoublePolicy::AVAILABLE.get(option) {
                    self.set_apple_double_policy(*policy, context);
                }
            }
            key::WRITE_LIMITS => {
                if let Some(profile) = ZipWriteProfile::ALL.get(option) {
                    self.set_zip_write_profile(*profile, context);
                }
            }
            key::ENCODING => {
                if let Some(encoding) = encodings().nth(option) {
                    self.draft_encoding(|choice| {
                        *choice = crate::filename_encoding_choice(*choice, encoding);
                    });
                }
            }
            key::CONCURRENCY => {
                if let Some(&choice) = JobConcurrency::ALL.get(option) {
                    self.operations.set_concurrency(choice);
                    self.save_setting(Change::JobConcurrency(choice), context);
                }
            }
            key::RETENTION
                if self.settings_recovery.is_none()
                    || !(cfg!(target_os = "macos") || self.windows_workspace) =>
            {
                if let Some(retention) = ActivityRetention::ALL.get(option) {
                    self.set_activity_retention(*retention, context);
                }
            }
            _ => {}
        }
    }

    fn draft_encoding(&mut self, change: impl FnOnce(&mut FilenameChoice)) {
        let Some(mut state) = self.forms.settings.take() else {
            return;
        };
        let mut choice = self.settings_encoding(&state);
        change(&mut choice);
        state.encoding = Some((self.generation, choice));
        self.forms.settings = Some(state);
    }

    fn edit_setting(&mut self, row: u16, text: &str, context: &egui::Context) {
        match row {
            key::NOT_ARCHIVES => {
                let list = Arc::new(stored::extension_list(text));
                if list != self.not_archives {
                    self.set_not_archives(list.clone());
                    self.save_setting(Change::NotArchives(list), context);
                }
            }
            saved_filters::NAME => self.rename_saved_filter(text, context),
            key::PLACE_NAME => {
                let selected = self.forms.settings.as_ref().and_then(|state| state.place);
                let name = text.trim();
                if let Some(index) = self.place_index(selected)
                    && let place = &mut self.favorite_places[index]
                    && place.label != name
                    && (1..=256).contains(&name.len())
                {
                    place.label = name.to_owned();
                    self.persist_favorites(context);
                }
            }
            _ => {}
        }
    }

    fn press_setting(&mut self, row: u16, context: &egui::Context) {
        match row {
            #[cfg(target_os = "macos")]
            key::REVEAL_SETTINGS if self.settings_read_only() => {
                self.run_help(crate::HelpItem::RevealSettings, context);
            }
            key::ENCODING_REVIEW => {
                let Some(state) = &self.forms.settings else {
                    return;
                };
                let choice = self.settings_encoding(state);
                let generation = self.generation;
                // The review takes the place of the list in the archive
                // window, so Settings must not cover it.
                self.close_form_for(
                    FormWindow::Settings,
                    MenuCommand::Workspace(WorkspaceCommand::ReviewSettingsFilenameFallback {
                        generation,
                        choice,
                    }),
                    context,
                );
            }
            presets::IMPORT => self.choose_preset_path(presets::PresetPath::Import),
            key::FORGET_PASSWORDS => {
                self.ask_from_settings(WorkspaceCommand::ForgetAllRememberedPasswords, context);
            }
            key::SHOW_ACTIVITY => {
                self.ask_from_settings(WorkspaceCommand::ShowActivity, context);
            }
            key::RESET => {
                self.ask_from_settings(WorkspaceCommand::ResetWorkspaceSettings, context);
            }
            _ => {}
        }
    }

    fn select_setting(&mut self, row: u16, item: Option<u32>) {
        let Some(state) = &mut self.forms.settings else {
            return;
        };
        match row {
            key::TOOLBAR_ITEMS => {
                if let Some(item) = item.and_then(toolbar_item) {
                    state.toolbar_item = item;
                }
            }
            key::COLUMNS => {
                if let Some(column) = list_column(item) {
                    state.column = column;
                }
            }
            key::EDITORS => state.editor = item,
            key::PLACES => state.place = item,
            key::FORMATS => state.formats.select(item),
            saved_filters::LIST => state.filters.select(item),
            presets::LIST => state.presets.select(item),
            _ => {}
        }
    }

    fn press_table_button(
        &mut self,
        row: u16,
        pressed: u16,
        item: Option<u32>,
        context: &egui::Context,
    ) {
        match (row, pressed) {
            (key::TOOLBAR_ITEMS, button::DEFAULTS) => {
                self.update_desktop_toolbar(DesktopToolbar::default(), context);
            }
            (key::TOOLBAR_ITEMS, button::UP | button::DOWN) => {
                let mut layout = self.desktop_toolbar_layout;
                let moved = item.and_then(toolbar_item);
                if let Some(from) = layout
                    .items()
                    .iter()
                    .position(|(candidate, _)| Some(*candidate) == moved)
                    && let Some(to) =
                        from.checked_add_signed(if pressed == button::UP { -1 } else { 1 })
                    && to < layout.items().len()
                {
                    layout.swap(from, to);
                    self.update_desktop_toolbar(layout, context);
                }
            }
            (key::COLUMNS, button::DEFAULTS) => {
                self.column_order = ColumnOrder::default();
                self.column_mask = ListColumn::initial_mask();
                self.save_archive_columns(context);
            }
            (key::COLUMNS, button::UP | button::DOWN) => {
                // Hidden columns have their place in the list too.
                if let Some(column) = list_column(item)
                    && let Some(before) =
                        self.column_order
                            .step(column, pressed == button::UP, u16::MAX)
                    && self.column_order.move_before(column, before)
                {
                    self.save_archive_columns(context);
                }
            }
            (saved_filters::LIST, _) => self.press_saved_filter(pressed, context),
            (presets::LIST, _) => self.press_preset_button(pressed, context),
            (key::EDITORS, button::REMOVE) => {
                let chosen = self
                    .preferred_editors
                    .keys()
                    .find(|extension| Some(table_key(extension.bytes())) == item)
                    .cloned();
                if let Some(extension) = chosen {
                    self.forget_editor(extension, context);
                }
            }
            (key::EDITORS, button::REMOVE_ALL) => {
                while let Some(extension) = self.preferred_editors.keys().next().cloned() {
                    self.forget_editor(extension, context);
                }
            }
            (key::PLACES, button::ADD) => {
                // The folder panel belongs to Settings where that window
                // stays open, and to the archive window otherwise.
                self.leave_for_a_question(FormWindow::Settings);
                self.request_add_favorite();
            }
            (key::PLACES, button::REMOVE) => {
                if let Some(index) = self.place_index(item) {
                    self.remove_favorite(index, context);
                    self.select_setting(key::PLACES, None);
                }
            }
            (key::PLACES, button::UP | button::DOWN) => {
                let Some(from) = self.place_index(item) else {
                    return;
                };
                let to = from.checked_add_signed(if pressed == button::UP { -1 } else { 1 });
                if let Some(to) = to.filter(|to| *to < self.favorite_places.len()) {
                    self.favorite_places.swap(from, to);
                    self.persist_favorites(context);
                    self.select_setting(key::PLACES, item);
                }
            }
            (key::FORMATS, formats::MAKE_DEFAULT) => self.make_default_for(item, context),
            _ => {}
        }
    }

    fn forget_editor(&mut self, extension: String, context: &egui::Context) {
        self.preferred_editors.remove(&extension);
        self.save_setting(
            Change::PreferredEditor {
                extension,
                id: None,
            },
            context,
        );
        if let Some(state) = &mut self.forms.settings {
            state.editor = None;
        }
    }
}

fn list_column(key: Option<u32>) -> Option<ListColumn> {
    ListColumn::ALL.get(usize::try_from(key?).ok()?).copied()
}

fn toolbar_key(item: ToolbarItem) -> usize {
    ToolbarItem::DEFAULT_ORDER
        .iter()
        .position(|candidate| *candidate == item)
        .unwrap_or(0)
}

fn toolbar_item(key: u32) -> Option<ToolbarItem> {
    ToolbarItem::DEFAULT_ORDER
        .get(usize::try_from(key).ok()?)
        .copied()
}
