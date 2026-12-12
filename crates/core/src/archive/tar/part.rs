//! A TAR that is one member of another archive, such as the control and
//! data members of a Debian package (#85): the listing, entries and reads of
//! the TAR provider, for a provider that finds the TAR somewhere else.

use std::borrow::Cow;
use std::collections::HashMap;

use super::super::stream::StreamFormat;
use super::super::{
    AppleDoubleContent, ArchiveEntry, ArchiveError, CancellationToken, EntryId, FilenamePolicy,
    FormatDetail, OpenProgressSink, SkipReason,
};
use super::entries;
use super::input::TarInput;
use super::parse::{self, End, Listed, ListedAppleDouble, Listing, Member, MemberKind, WalkBudget};

/// The members of a TAR, read in one pass.
#[derive(Debug)]
pub(in crate::archive) struct TarPart {
    listing: Listing,
}

/// The entries a [`TarPart`] shows, and the member each one is.
pub(in crate::archive) struct TarPartEntries {
    pub entries: Vec<ArchiveEntry>,
    /// The member of each entry, by its place in `entries`.
    pub members: Vec<usize>,
    /// The member whose data each entry reads.
    pub data: Vec<usize>,
    pub skips: HashMap<EntryId, SkipReason>,
    pub apple_double: HashMap<EntryId, AppleDoubleContent>,
    pub warnings: Vec<String>,
}

/// Where a member's data is in the TAR, and how much of it there is.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct TarData {
    /// The first byte of the content.
    pub offset: u64,
    /// The first byte after the member.
    pub end: u64,
    /// The content's size, holes included.
    pub size: u64,
}

impl TarPart {
    /// Read every member of the TAR `input` holds, to its end. `progress`
    /// gets the bytes of the file read, the bytes of the TAR passed and the
    /// members found.
    pub(in crate::archive) fn list(
        input: &mut dyn TarInput,
        (max_metadata, max_members): (u64, u64),
        progress: &mut dyn FnMut(u64, u64, u64),
    ) -> Result<Self, ArchiveError> {
        let budget = WalkBudget {
            max_metadata,
            max_members,
        };
        let mut report = |at: Listed| progress(at.source, at.tar, at.members);
        parse::list(input, budget, true, &mut report).map(|listing| Self { listing })
    }

    pub(in crate::archive) fn len(&self) -> usize {
        self.listing.members.len()
    }

    /// Why the members after the listed ones could not be read.
    pub(in crate::archive) fn damage(&self) -> Option<&str> {
        self.listing
            .damage
            .as_ref()
            .map(|damage| damage.reason.as_str())
    }

    /// The end marker is missing, so the TAR may be cut at a member.
    pub(in crate::archive) fn cut(&self) -> bool {
        self.listing.damage.is_none() && self.listing.end == End::Missing
    }

    /// The offset after the last member.
    pub(in crate::archive) fn end(&self) -> u64 {
        self.listing.end_offset
    }

    /// The variant's name, such as GNU.
    pub(in crate::archive) fn variant(&self) -> &'static str {
        entries::variant_of(&self.listing).name()
    }

    /// The entries, with IDs that count from `first_id`.
    pub(in crate::archive) fn entries(
        &self,
        policy: &FilenamePolicy,
        first_id: EntryId,
        outer: Option<StreamFormat>,
        work: (&CancellationToken, &OpenProgressSink),
    ) -> Result<TarPartEntries, ArchiveError> {
        let built = entries::build(&self.listing, policy, first_id, outer, work, &mut |_| {})?;
        let mut entries = built.entries;
        for entry in &mut entries {
            entry.id += first_id;
            if let Some(super::super::EntryLink::HardLink { source }) = &mut entry.link {
                *source += first_id;
            }
        }
        Ok(TarPartEntries {
            entries,
            members: built.members,
            data: built.data,
            skips: built
                .skips
                .into_iter()
                .map(|(id, skip)| (id + first_id, skip))
                .collect(),
            apple_double: built
                .apple_double
                .into_iter()
                .map(|(id, found)| (id + first_id, content(found)))
                .collect(),
            warnings: built.warnings,
        })
    }

    fn member(&self, member: usize) -> Result<Cow<'_, Member>, ArchiveError> {
        self.listing.members.get(member)
    }

    /// The stored name of a member, without a leading `./`.
    pub(in crate::archive) fn name(&self, member: usize) -> Result<Vec<u8>, ArchiveError> {
        let member = self.member(member)?;
        Ok(entries::trim_current(&member.name).to_vec())
    }

    /// What Info shows for a member.
    pub(in crate::archive) fn details(
        &self,
        member: usize,
    ) -> Result<Vec<FormatDetail>, ArchiveError> {
        Ok(entries::member_details(self.member(member)?.as_ref()))
    }

    /// Where the data of a member is; `None` for one without any.
    pub(in crate::archive) fn data(&self, member: usize) -> Result<Option<TarData>, ArchiveError> {
        let member = self.member(member)?;
        let holds = match member.kind {
            MemberKind::File => true,
            MemberKind::HardLink => member.stored_size > 0,
            _ => false,
        };
        Ok(holds.then(|| TarData {
            offset: member.content_offset(),
            end: member.end_offset(),
            size: member.size,
        }))
    }

    /// Copy a member's content from `input`, which is at its first byte.
    pub(in crate::archive) fn copy(
        &self,
        input: &mut dyn TarInput,
        member: usize,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        parse::copy_content(
            input,
            self.member(member)?.as_ref(),
            &self.listing.maps,
            sink,
        )
    }
}

fn content(found: ListedAppleDouble) -> AppleDoubleContent {
    match found {
        ListedAppleDouble::Metadata(summary) => AppleDoubleContent::Metadata { summary },
        ListedAppleDouble::NoHeader => AppleDoubleContent::NotAppleDouble,
        ListedAppleDouble::TooLarge => AppleDoubleContent::TooLarge,
        ListedAppleDouble::NotMetadata(reason) => AppleDoubleContent::NotMetadata { reason },
    }
}

pub(in crate::archive) fn resolve(
    raw: &[u8],
    declared_utf8: bool,
    choice: super::super::FilenameChoice,
) -> super::super::NameResolution {
    entries::resolve(raw, declared_utf8, choice)
}

pub(in crate::archive) fn utc_text(seconds: i64) -> Option<String> {
    entries::utc_text(seconds)
}

pub(in crate::archive) fn trim_current(raw: &[u8]) -> &[u8] {
    entries::trim_current(raw)
}
