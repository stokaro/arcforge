//! Brand files and the document types whose icons the operating system uses.
use std::collections::BTreeSet;

use super::quicklook::{CONTENT_TYPES, OPEN_ONLY_TYPES, UNPACKER_CONTENT_TYPES};
use super::{DOLPHIN_ARCHIVE_MENU, DOLPHIN_FOLDER_MENU, DOLPHIN_SERVICE_MENU};
use crate::variant::Variant;

mod verify;
pub(super) use verify::verify_inputs;

const MAC: &str = include_str!("../../../assets/brand/mac-document-types.txt");
const LINUX: &str = include_str!("../../../assets/brand/linux-document-types.txt");
const GROUPS: &str = include_str!("../../../assets/brand/documents.txt");

/// AppKit looks up CFBundleTypeIconFile by file name. The two ZIP UTIs share
/// the same artwork. Choose from the extension's existing type list so adding
/// an icon cannot claim a new type or broaden the viewer's file access.
pub(super) fn mac_documents(variant: Variant) -> impl Iterator<Item = (&'static str, String)> {
    let types = if variant.has_quick_look_extension() {
        [&CONTENT_TYPES[..], &OPEN_ONLY_TYPES].concat()
    } else {
        UNPACKER_CONTENT_TYPES.to_vec()
    };
    types.into_iter().map(|uti| {
        let extension = MAC
            .lines()
            .filter_map(|line| line.split_once(' '))
            .find_map(|(ext, id)| (id == uti).then_some(ext))
            .unwrap_or_else(|| panic!("missing document icon for {uti}"));
        (
            uti,
            format!("ArcForge-{}.icns", extension.to_ascii_uppercase()),
        )
    })
}

/// Negative indexes refer to stable RT_GROUP_ICON resource IDs. Aliases of
/// a ProgID share its format's picture, even after an installer upgrade.
pub(super) fn windows_resource(prog_id: &str) -> Option<u16> {
    let name = prog_id.strip_prefix("ArcForge.")?;
    GROUPS
        .lines()
        .filter(|row| !row.starts_with('#'))
        .find_map(|row| {
            let mut fields = row.split_ascii_whitespace();
            let number = fields.next()?;
            let format = fields.next()?;
            if format
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .eq(name.chars())
            {
                number.parse().ok()
            } else {
                None
            }
        })
}

pub(crate) fn application_icon_files(target: &str, variant: Variant) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let mut add = |source: &str, destination: &str| {
        files.push((format!("assets/brand/{source}"), destination.to_owned()));
    };
    if target.contains("apple") {
        let app = variant.application();
        let prefix = if variant == Variant::UnpackerFree {
            "unpacker/"
        } else {
            ""
        };
        for file in [format!("{}.icns", app.icon), "Assets.car".to_owned()] {
            add(
                &format!("{prefix}{file}"),
                &app.contents(&format!("Resources/{file}")),
            );
        }
        let unique: BTreeSet<_> = mac_documents(variant).map(|(_, icon)| icon).collect();
        for file in unique {
            add(
                &format!("documents/{file}"),
                &app.contents(&format!("Resources/{file}")),
            );
        }
    } else if target.contains("linux") {
        add(
            "org.stokaro.arcforge.desktop",
            "share/applications/org.stokaro.arcforge.desktop",
        );
        add(
            "org.stokaro.arcforge.folder.desktop",
            "share/applications/org.stokaro.arcforge.folder.desktop",
        );
        add(
            "org.stokaro.arcforge.compress.desktop",
            DOLPHIN_SERVICE_MENU,
        );
        add(
            "org.stokaro.arcforge.archive-actions.desktop",
            DOLPHIN_ARCHIVE_MENU,
        );
        add(
            "org.stokaro.arcforge.folder-action.desktop",
            DOLPHIN_FOLDER_MENU,
        );
        let theme = "share/icons/hicolor";
        add(
            "arcforge.svg",
            &format!("{theme}/scalable/apps/org.stokaro.arcforge.svg"),
        );
        add(
            "arcforge-symbolic.svg",
            &format!("{theme}/symbolic/apps/org.stokaro.arcforge-symbolic.svg"),
        );
        for size in [16, 22, 24, 32, 48, 64, 96, 128, 256, 512] {
            add(
                &format!("hicolor/{size}.png"),
                &format!("{theme}/{size}x{size}/apps/org.stokaro.arcforge.png"),
            );
        }
        for row in LINUX.lines() {
            let (ext, mime) = row.split_once(' ').expect("Linux document icon and type");
            let name = mime.replace('/', "-");
            add(
                &format!("hicolor/{ext}.svg"),
                &format!("{theme}/scalable/mimetypes/{name}.svg"),
            );
            for size in [16, 22, 24, 32, 48, 64] {
                add(
                    &format!("hicolor/{ext}-{size}.png"),
                    &format!("{theme}/{size}x{size}/mimetypes/{name}.png"),
                );
            }
        }
    } else if target.contains("windows") {
        add("ArcForge.ico", "ArcForge.ico");
    }
    files
}
