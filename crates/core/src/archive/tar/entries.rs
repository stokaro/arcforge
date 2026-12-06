//! The entries a TAR listing shows: names decoded under the filename
//! policy, kinds, links and the facts Info shows for each member.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::super::stream::StreamFormat;
use super::super::{
    AppleDoubleOf, ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, EntryKind,
    EntryLink, FilenameChoice, FilenameEncoding, FilenamePolicy, FormatDetail, ModifiedTime,
    NameProvenance, NameResolution, NameState, OpenPhase, OpenProgress, OpenProgressSink,
    SkipReason,
};
use super::TarVariant;
use super::header::HeaderFormat;
use super::parse::{Listing, Member, MemberKind, NameSource, Role};
use super::pax::Timestamp;

/// What the listing shows, and which member each entry is.
pub(super) struct Built {
    pub entries: Vec<ArchiveEntry>,
    /// The member index of each entry, by entry ID.
    pub members: Vec<usize>,
    /// The member whose data each entry reads: a hard link without data
    /// reads the file it links to.
    pub data: Vec<usize>,
    /// The member each hard link without data names, which a save keeps:
    /// a rename of it changes the link, and it cannot be deleted alone.
    pub targets: HashMap<EntryId, usize>,
    /// Entries with nothing to create, and why extraction skips them.
    pub skips: HashMap<EntryId, SkipReason>,
    /// The AppleDouble members, and what each describes.
    pub apple_double: HashMap<EntryId, AppleDoubleOf>,
    pub warnings: Vec<String>,
    /// Some name is neither UTF-8 nor declared UTF-8.
    pub legacy_names: bool,
}

/// The variant an archive is written in: GNU when any header uses GNU's
/// layout or extensions, PAX when any member has extended records, USTAR
/// otherwise (Seventh Edition archives included).
pub(super) fn variant_of(listing: &Listing) -> TarVariant {
    if listing.members.any_gnu {
        TarVariant::Gnu
    } else if listing.members.any_pax {
        TarVariant::Pax
    } else {
        TarVariant::Ustar
    }
}

/// Whether every header is a Seventh Edition header, without a magic.
pub(super) fn is_v7(listing: &Listing) -> bool {
    !listing.members.is_empty() && listing.members.all_v7
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Leading `./` components carry no name: `./a` is `a`. A leading `/`
/// stays, so extraction refuses the absolute path.
pub(super) fn trim_current(raw: &[u8]) -> &[u8] {
    let mut name = raw;
    while let Some(rest) = name.strip_prefix(b"./") {
        name = rest;
        while let Some(more) = name.strip_prefix(b"/") {
            name = more;
        }
    }
    name
}

fn escaped(raw: &[u8], encoding: Option<FilenameEncoding>) -> NameResolution {
    let mut display = String::new();
    for byte in raw {
        let _ = write!(display, "\\x{byte:02x}");
    }
    NameResolution {
        display,
        encoding,
        provenance: NameProvenance::EscapedBytes,
        state: NameState::Invalid,
        diagnostics: vec!["The stored name cannot be decoded with the selected encoding.".into()],
        candidates: Vec::new(),
        selected_candidate: None,
    }
}

fn resolved(
    display: String,
    encoding: Option<FilenameEncoding>,
    provenance: NameProvenance,
    state: NameState,
    diagnostics: Vec<String>,
) -> NameResolution {
    NameResolution {
        display,
        encoding,
        provenance,
        state,
        diagnostics,
        candidates: Vec::new(),
        selected_candidate: None,
    }
}

/// Decode a stored name. A PAX name is UTF-8 by declaration. Other names
/// declare nothing: ASCII is exact, other UTF-8 is taken as UTF-8, which
/// every current tar writes, and other bytes need an encoding, provisionally
/// CP437 until the user chooses one.
pub(super) fn resolve(raw: &[u8], declared_utf8: bool, choice: FilenameChoice) -> NameResolution {
    if raw.contains(&0) {
        return escaped(raw, None);
    }
    if declared_utf8 {
        let diagnostics = if choice.encoding.is_some() || choice.recovery {
            vec![
                "The archive declares this name as UTF-8, so a fallback encoding does not apply."
                    .into(),
            ]
        } else {
            Vec::new()
        };
        return match std::str::from_utf8(raw) {
            Ok(text) => resolved(
                text.to_owned(),
                Some(FilenameEncoding::Utf8),
                NameProvenance::DeclaredUtf8,
                NameState::Resolved,
                diagnostics,
            ),
            Err(_) => escaped(raw, Some(FilenameEncoding::Utf8)),
        };
    }
    if raw.is_ascii() {
        return resolved(
            String::from_utf8_lossy(raw).into_owned(),
            None,
            NameProvenance::Ascii,
            NameState::Resolved,
            Vec::new(),
        );
    }
    if let Some(encoding) = choice.encoding {
        return match super::super::names::decode(raw, encoding) {
            Some(text) => resolved(
                text,
                Some(encoding),
                NameProvenance::UserFallback,
                NameState::Resolved,
                Vec::new(),
            ),
            None => escaped(raw, Some(encoding)),
        };
    }
    if let Ok(text) = std::str::from_utf8(raw) {
        return resolved(
            text.to_owned(),
            Some(FilenameEncoding::Utf8),
            NameProvenance::UndeclaredUtf8,
            NameState::Resolved,
            Vec::new(),
        );
    }
    match super::super::names::decode(raw, FilenameEncoding::Cp437) {
        Some(text) => resolved(
            text,
            Some(FilenameEncoding::Cp437),
            NameProvenance::ProvisionalCp437,
            NameState::Provisional,
            vec![
                "The name is not UTF-8 and the archive does not say which encoding it uses.".into(),
            ],
        ),
        None => escaped(raw, None),
    }
}

/// The file type bits of a POSIX mode, for what Info shows and for the
/// extraction planner, which skips devices and FIFOs.
fn type_bits(kind: MemberKind) -> u32 {
    match kind {
        MemberKind::File | MemberKind::HardLink => 0o100_000,
        MemberKind::Directory => 0o040_000,
        MemberKind::Symlink => 0o120_000,
        MemberKind::CharDevice => 0o020_000,
        MemberKind::BlockDevice => 0o060_000,
        MemberKind::Fifo => 0o010_000,
        MemberKind::Other(_) => 0,
    }
}

pub(super) fn utc_text(seconds: i64) -> Option<String> {
    let time = jiff::Timestamp::from_second(seconds).ok()?;
    Some(time.strftime("%Y-%m-%d %H:%M:%S").to_string())
}

fn time_text(time: Timestamp) -> String {
    let whole = utc_text(time.seconds).unwrap_or_else(|| time.seconds.to_string());
    if time.nanos == 0 {
        format!("{whole} UTC")
    } else {
        let fraction = format!("{:09}", time.nanos);
        format!("{whole}.{} UTC", fraction.trim_end_matches('0'))
    }
}

/// Build the entries of a listing. `visit` sees every member in order,
/// including those that are not entries, so a caller that needs each one
/// does not read the index again.
pub(super) fn build(
    listing: &Listing,
    policy: &FilenamePolicy,
    outer: Option<StreamFormat>,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
    visit: &mut dyn FnMut(&Member),
) -> Result<Built, ArchiveError> {
    let total = listing.members.len() as u64;
    let mut entries: Vec<ArchiveEntry> = Vec::new();
    let mut members = Vec::new();
    let mut data = Vec::new();
    let mut warnings = Vec::new();
    let mut legacy_names = false;
    // The latest entry with each stored name, for hard links.
    let mut by_name: HashMap<Vec<u8>, EntryId> = HashMap::new();
    // Hard links without data, resolved once every entry is known.
    let mut links: Vec<HardLink> = Vec::new();
    let mut skips = HashMap::new();
    // Regular files named `._name` that start with the AppleDouble header.
    let mut apple_candidates: Vec<(EntryId, Vec<u8>)> = Vec::new();
    let mut displays: HashMap<String, EntryId> = HashMap::new();
    let mut folded: HashMap<String, EntryId> = HashMap::new();
    let codec = outer.map_or("stored", StreamFormat::codec);
    listing.members.for_each(|index, member| {
        if index % 1024 == 0 {
            cancel.check()?;
            progress.report(OpenProgress::entries(
                OpenPhase::Listing,
                index as u64,
                Some(total),
            ));
        }
        visit(member);
        match &member.role {
            Role::Entry => {}
            Role::Label => {
                warnings.push(format!(
                    "The archive has the volume label {}.",
                    String::from_utf8_lossy(&member.name)
                ));
                return Ok(());
            }
            Role::Global | Role::Root => return Ok(()),
        }
        let id = entries.len() as EntryId;
        legacy_names |= !member.name_declared_utf8 && std::str::from_utf8(&member.name).is_err();
        let choice = policy.choice_for(id);
        let stored = trim_current(&member.name);
        let mut name = resolve(stored, member.name_declared_utf8, choice);
        if member.kind == MemberKind::Directory
            && name.provenance != NameProvenance::EscapedBytes
            && !name.display.ends_with('/')
        {
            name.display.push('/');
        }
        let mut entry_warnings = member.warnings.clone();
        let (kind, link) = match member.kind {
            MemberKind::File => (EntryKind::File, None),
            MemberKind::Directory => (EntryKind::Directory, None),
            MemberKind::Symlink => {
                let target = resolve(&member.link, member.link_declared_utf8, choice);
                (
                    EntryKind::Symlink,
                    Some(EntryLink::Symbolic {
                        target: Some(target.display),
                        directory: None,
                        junction: false,
                    }),
                )
            }
            MemberKind::HardLink if member.stored_size > 0 => {
                // A hard link that carries data is read as a file.
                (EntryKind::File, None)
            }
            MemberKind::HardLink => {
                let earlier = by_name.get(trim_current(&member.link)).copied();
                links.push(HardLink {
                    id,
                    named: earlier,
                    link: earlier
                        .is_none()
                        .then(|| trim_current(&member.link).to_vec()),
                    mode: member.mode,
                });
                (EntryKind::Special, None)
            }
            MemberKind::CharDevice | MemberKind::BlockDevice | MemberKind::Fifo => {
                (EntryKind::Special, None)
            }
            MemberKind::Other(flag) => {
                entry_warnings.push(format!(
                    "Member type '{}' is not read, and extraction skips it.",
                    char::from(flag).escape_default()
                ));
                skips.insert(id, SkipReason::UnknownType);
                (EntryKind::Special, None)
            }
        };
        let size = match kind {
            EntryKind::File if !matches!(link, Some(EntryLink::HardLink { .. })) => member.size,
            _ => 0,
        };
        if let Some(&first) = displays.get(&name.display) {
            entry_warnings.push(format!(
                "The name also occurs at entry {first}; tar writes the later member over the earlier one."
            ));
        } else {
            displays.insert(name.display.clone(), id);
            let key = super::super::extraction::portable_collision_key(&name.display);
            if let Some(&first) = folded.get(&key) {
                entry_warnings.push(format!(
                    "The name differs from entry {first} only in case or Unicode normalization."
                ));
            } else {
                folded.insert(key, id);
            }
        }
        let data_member = match link {
            Some(EntryLink::HardLink { source }) => members[source as usize],
            _ => index,
        };
        let mode = member.mode.unwrap_or(0);
        let seconds = member.mtime.map(|time| time.seconds);
        let entry = ArchiveEntry {
            id,
            raw_name_hex: hex(&member.name),
            raw_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            flags: 0,
            raw_local_name_hex: hex(&member.name),
            raw_local_extra_hex: String::new(),
            local_flags: 0,
            compressed_size: if outer.is_none() { member.stored_size } else { 0 },
            size,
            compression_method: 0,
            crc32: 0,
            kind,
            unix_mode: (type_bits(member.kind) != 0).then(|| type_bits(member.kind) | mode),
            posix_permissions: matches!(kind, EntryKind::File | EntryKind::Directory)
                .then_some(mode)
                .filter(|_| member.mode.is_some()),
            is_directory: kind == EntryKind::Directory,
            encrypted: false,
            local_header_offset: member.header_offset,
            modified: seconds.and_then(utc_text),
            modified_time: ModifiedTime {
                utc_seconds: seconds,
                dos_seconds: None,
            },
            warnings: entry_warnings,
            container: EntryFacts {
                size: Some(size),
                packed_size: outer.is_none().then_some(member.stored_size),
                checksums: Vec::new(),
                codec: Some(codec.into()),
            },
            link,
            name,
        };
        by_name.insert(stored.to_vec(), id);
        if member.apple_double && entry.kind == EntryKind::File && entry.link.is_none() {
            apple_candidates.push((id, stored.to_vec()));
        }
        entries.push(entry);
        data.push(data_member);
        members.push(index);
        Ok(())
    })?;
    cancel.check()?;
    let apple_double = apple_candidates
        .into_iter()
        .filter_map(|(id, stored)| Some((id, apple_double_of(&stored, &by_name)?)))
        .collect();
    let targets = resolve_links(
        links,
        &by_name,
        (&mut entries, &mut data, &mut skips),
        &members,
    );
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        total,
        Some(total),
    ));
    Ok(Built {
        entries,
        members,
        data,
        targets,
        skips,
        apple_double,
        warnings,
        legacy_names,
    })
}

/// What the AppleDouble member stored as `stored` describes: the latest
/// entry `name` for `._name` in the same folder, or the archive's own
/// folder for `._.` at the top. `None` when nothing in the archive has that
/// name, so the member is an ordinary file.
fn apple_double_of(stored: &[u8], by_name: &HashMap<Vec<u8>, EntryId>) -> Option<AppleDoubleOf> {
    if stored == b"._." {
        return Some(AppleDoubleOf::Root);
    }
    // The folder part keeps its slash, so an absolute name pairs only with
    // an absolute name, which extraction refuses.
    let leaf_start = stored
        .iter()
        .rposition(|&byte| byte == b'/')
        .map_or(0, |slash| slash + 1);
    let (folder, leaf) = stored.split_at(leaf_start);
    let companion = leaf.strip_prefix(b"._")?;
    let name = if companion == b"." {
        // `folder/._.` describes the folder itself.
        folder
            .strip_suffix(b"/")
            .filter(|name| !name.is_empty())?
            .to_vec()
    } else {
        [folder, companion].concat()
    };
    let mut slashed = name.clone();
    slashed.push(b'/');
    // A later member with the name replaces an earlier one.
    [by_name.get(&name), by_name.get(&slashed)]
        .into_iter()
        .flatten()
        .copied()
        .max()
        .map(AppleDoubleOf::Entry)
}

/// A hard link without data, as the listing found it.
struct HardLink {
    id: EntryId,
    /// The latest earlier entry with the name it links to.
    named: Option<EntryId>,
    /// The name, kept when no earlier entry has it.
    link: Option<Vec<u8>>,
    mode: Option<u32>,
}

/// What a chain of hard links ends at.
#[derive(Clone)]
enum Terminal {
    /// A file, and the member whose data it reads.
    File(usize),
    /// A symbolic link and its target: a hard link to it is the same link.
    Symbolic(String),
    Unresolved,
}

/// Resolve the hard links without data. A link names the latest earlier
/// entry with its name, else the latest later one (a link stored before its
/// file), and may name another hard link. A link to a symbolic link becomes
/// a symbolic link with the same target, which is what a hard link to one
/// is. A link to a folder, a device, itself or nothing in the archive stays
/// a special entry that extraction reports and skips. Returns the member
/// each link names.
fn resolve_links(
    links: Vec<HardLink>,
    by_name: &HashMap<Vec<u8>, EntryId>,
    (entries, data, skips): (
        &mut [ArchiveEntry],
        &mut [usize],
        &mut HashMap<EntryId, SkipReason>,
    ),
    members: &[usize],
) -> HashMap<EntryId, usize> {
    let named: HashMap<EntryId, Option<EntryId>> = links
        .iter()
        .map(|link| {
            let named = link.named.or_else(|| {
                let name = link.link.as_deref()?;
                by_name.get(name).copied().filter(|&found| found != link.id)
            });
            (link.id, named)
        })
        .collect();
    let mut terminals: HashMap<EntryId, Terminal> = HashMap::new();
    for link in &links {
        // Follow the chain to an entry that is not a link without data;
        // every link on the way ends at the same place.
        let mut walk = vec![link.id];
        let mut seen = HashSet::from([link.id]);
        let terminal = loop {
            let last = *walk.last().expect("starts with the link");
            if let Some(known) = terminals.get(&last) {
                break known.clone();
            }
            let Some(next) = named[&last] else {
                break Terminal::Unresolved;
            };
            if named.contains_key(&next) {
                if !seen.insert(next) {
                    break Terminal::Unresolved;
                }
                walk.push(next);
                continue;
            }
            let entry = &entries[next as usize];
            break match (&entry.kind, &entry.link) {
                (EntryKind::File, _) => Terminal::File(data[next as usize]),
                (
                    EntryKind::Symlink,
                    Some(EntryLink::Symbolic {
                        target: Some(target),
                        ..
                    }),
                ) => Terminal::Symbolic(target.clone()),
                _ => Terminal::Unresolved,
            };
        };
        for id in walk {
            terminals.entry(id).or_insert_with(|| terminal.clone());
        }
    }
    let mut targets = HashMap::new();
    for link in links {
        let id = link.id as usize;
        let source = named[&link.id];
        if let Some(source) = source {
            targets.insert(link.id, members[source as usize]);
        }
        let shown = |entries: &[ArchiveEntry]| match source {
            Some(source) => entries[source as usize].name.display.clone(),
            None => link
                .link
                .as_deref()
                .map(|name| String::from_utf8_lossy(name).into_owned())
                .unwrap_or_default(),
        };
        let mode = link.mode.unwrap_or(0);
        match (terminals[&link.id].clone(), source) {
            (Terminal::File(member), Some(source)) => {
                let entry = &mut entries[id];
                entry.kind = EntryKind::File;
                entry.link = Some(EntryLink::HardLink { source });
                entry.posix_permissions = link.mode;
                data[id] = member;
            }
            (Terminal::Symbolic(target), _) => {
                let name = shown(entries);
                let entry = &mut entries[id];
                entry.kind = EntryKind::Symlink;
                entry.link = Some(EntryLink::Symbolic {
                    target: Some(target),
                    directory: None,
                    junction: false,
                });
                entry.unix_mode = Some(type_bits(MemberKind::Symlink) | mode);
                entry.warnings.push(format!(
                    "A hard link to the symbolic link {name}: it is extracted as a symbolic link with the same target."
                ));
            }
            _ => {
                let name = shown(entries);
                entries[id].warnings.push(format!(
                    "A hard link to {name}, which is not a file or symbolic link in the archive: it is not extracted."
                ));
                skips.insert(link.id, SkipReason::LinkUnresolved);
            }
        }
    }
    targets
}

/// The items Info shows, and how many records came after them.
pub(super) fn shown(items: impl Iterator<Item = String>, more: u64) -> String {
    let mut text = items.collect::<Vec<_>>().join(", ");
    if more > 0 {
        let _ = write!(
            text,
            ", and {more} more {}",
            if more == 1 { "record" } else { "records" }
        );
    }
    text
}

/// What Info shows for one member.
pub(super) fn member_details(member: &Member) -> Vec<FormatDetail> {
    let mut details = Vec::new();
    let mut push = |label, value: String| details.push(FormatDetail::new(label, value));
    let kind = match member.kind {
        MemberKind::File => "File".to_owned(),
        MemberKind::Directory => "Folder".to_owned(),
        MemberKind::Symlink => "Symbolic link".to_owned(),
        MemberKind::HardLink => "Hard link".to_owned(),
        MemberKind::CharDevice => "Character device (not created)".to_owned(),
        MemberKind::BlockDevice => "Block device (not created)".to_owned(),
        MemberKind::Fifo => "FIFO (not created)".to_owned(),
        MemberKind::Other(flag) => {
            format!("Type '{}' (not read)", char::from(flag).escape_default())
        }
    };
    push("Member type", kind);
    push(
        "Header",
        match member.format {
            HeaderFormat::V7 => "V7",
            HeaderFormat::Ustar => "USTAR",
            HeaderFormat::Gnu => "GNU",
            HeaderFormat::Star => "star",
        }
        .to_owned(),
    );
    push(
        "Name stored in",
        match member.name_source {
            NameSource::Header => "Header",
            NameSource::GnuLong => "GNU long-name record",
            NameSource::Pax => "PAX path record",
            NameSource::SparseName => "PAX GNU.sparse.name record",
        }
        .to_owned(),
    );
    if let Some(mode) = member.mode {
        push("Mode", format!("{mode:04o}"));
    }
    let owner = |id: Option<u64>, name: &[u8]| -> Option<String> {
        match (id, name.is_empty()) {
            (None, true) => None,
            (Some(id), true) => Some(id.to_string()),
            (None, false) => Some(String::from_utf8_lossy(name).into_owned()),
            (Some(id), false) => Some(format!("{} ({id})", String::from_utf8_lossy(name))),
        }
    };
    if let Some(user) = owner(member.uid, &member.uname) {
        push("Owner", user);
    }
    if let Some(group) = owner(member.gid, &member.gname) {
        push("Group", group);
    }
    if let Some(time) = member.mtime
        && time.nanos != 0
    {
        push("Modified (exact)", time_text(time));
    }
    if let Some(time) = member.atime {
        push("Accessed", time_text(time));
    }
    if let Some(time) = member.ctime {
        push("Changed", time_text(time));
    }
    if let Some((major, minor)) = member.device {
        push("Device", format!("{major}, {minor}"));
    }
    if let Some(sparse) = &member.sparse {
        let stored = member.stored_size - sparse.map_bytes;
        push(
            "Sparse",
            format!(
                "{} segments, {stored} of {} bytes stored ({})",
                sparse.segments,
                member.size,
                sparse.format.label()
            ),
        );
    }
    if !member.xattrs.is_empty() {
        let names = member
            .xattrs
            .items
            .iter()
            .map(|(name, length)| format!("{name} ({length} bytes)"));
        push("Extended attributes", shown(names, member.xattrs.more));
    }
    if !member.acls.is_empty() {
        push(
            "ACLs",
            shown(member.acls.items.iter().cloned(), member.acls.more),
        );
    }
    if !member.other_keys.is_empty() {
        push(
            "Other PAX records",
            shown(
                member.other_keys.items.iter().cloned(),
                member.other_keys.more,
            ),
        );
    }
    if let Some(at) = member.global_at
        && member.role != Role::Global
    {
        push(
            "PAX global records",
            format!("From the global header at byte {at}"),
        );
    }
    push("Header offset", member.header_offset.to_string());
    details
}
