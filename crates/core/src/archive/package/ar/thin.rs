//! GNU thin archives reference files instead of containing their bytes.
//! List names without opening them. Even an approved member must be a
//! regular, unlinked sibling. Reuse the resolver's pinned directory and
//! no-follow path on every reopen.

use super::{ArchiveError, Contents, Header, Opening, Part, Section};
use crate::archive::source::{
    PartFile, Parts, SidecarAccess, SidecarKind, SidecarPolicy, SidecarReference, SidecarResolver,
    validate_sidecar_name,
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

type Chosen = Result<Arc<PartFile>, Box<ArchiveError>>;

/// Each part number in a thin library names a sidecar, never a range of
/// the index. Duplicate references share one part and one handle budget.
#[derive(Debug)]
pub(in crate::archive::package) struct Files {
    pub parts: Option<Arc<Parts>>,
    members: Vec<Chosen>,
}

impl Files {
    pub fn file(&self, index: usize) -> Result<&Arc<PartFile>, ArchiveError> {
        self.members[index]
            .as_ref()
            .map_err(|error| (**error).clone())
    }
    pub fn check(&self) -> Result<(), ArchiveError> {
        if let Some(parts) = &self.parts {
            parts.check_unchanged()?;
        }
        Ok(())
    }
    pub fn include_in(&self, revision: &mut sha2::Sha256) {
        use sha2::Digest;
        for result in &self.members {
            let Ok(file) = result else {
                revision.update([0]);
                continue;
            };
            revision.update([1]);
            revision.update(file.len().to_le_bytes());
            revision.update(file.path().as_os_str().as_encoded_bytes());
            if let Some(time) = file
                .modified()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            {
                revision.update(time.as_nanos().to_le_bytes());
            }
        }
    }
}

fn resolve(
    access: &SidecarAccess,
    parts: &Arc<Parts>,
    name: &str,
    size: u64,
) -> Result<Arc<PartFile>, ArchiveError> {
    let reference = SidecarReference::Stored(name.to_owned());
    let deny = |reason: &str| ArchiveError::SidecarDenied {
        kind: "thin archive member".into(),
        reference: name.to_owned(),
        reason: reason.into(),
        selectable: true,
        native: Box::new(reference.native()),
    };
    let Some(choice) = access.resolver.policy().chosen_path(&reference) else {
        return Err(deny("choose the file of this name beside the thin archive"));
    };
    let Some(folder) = parts.resolver().policy().roots().first() else {
        return Err(deny("the thin archive has no source folder"));
    };
    if std::path::absolute(choice)? != std::path::absolute(folder.join(name))? {
        return Err(deny(
            "choose the file of this name in the same folder as the thin archive",
        ));
    }
    // Never open the path passed to approve(). The folder resolver rejects
    // links and rechecks the folder, including after a handle was evicted.
    let file = parts.resolve(
        SidecarKind::BackingFile,
        reference.clone(),
        &[access.selected],
        &access.budget,
    )?;
    if file.len() != size {
        parts.forget(&file);
        return Err(deny(
            "the file size differs from the size in the thin archive",
        ));
    }
    Ok(file)
}

pub(super) fn attach(
    opening: &Opening<'_>,
    archive: &Path,
    sidecars: Option<&SidecarAccess>,
    headers: Vec<Header>,
    mut contents: Contents,
) -> Result<Contents, ArchiveError> {
    let parts = sidecars.map(|access| {
        let mut policy = SidecarPolicy::siblings_of(archive);
        policy.max_open_handles = access.resolver.policy().max_open_handles;
        policy.backing_files_in_roots = true;
        Parts::new(
            Arc::new(SidecarResolver::new(policy)),
            opening.meter.counter(),
            &access.budget,
        )
    });
    let mut files = Files {
        parts,
        members: Vec::new(),
    };
    let mut by_name = BTreeMap::<String, usize>::new();
    let mut items = Vec::new();
    for header in headers.into_iter().filter(|h| !h.is_table()) {
        opening.cancel.check()?;
        let name = std::str::from_utf8(&header.name).map_err(|_| {
            ArchiveError::Unsupported("a thin archive member name is not UTF-8".into())
        })?;
        validate_sidecar_name(name).map_err(ArchiveError::InvalidArchive)?;
        let part = if let Some(&part) = by_name.get(name) {
            if contents.parts[part].window.length != header.data.length {
                return Err(ArchiveError::InvalidArchive(
                    "thin archive references one file with two sizes".into(),
                ));
            }
            part
        } else {
            opening.charge(256 + name.len() as u64)?;
            let part = files.members.len();
            let chosen = match (sidecars, &files.parts) {
                (Some(access), Some(parts)) => resolve(access, parts, name, header.data.length),
                _ => Err(ArchiveError::Unsupported(
                    "a thin archive inside another source cannot read external files".into(),
                )),
            };
            match chosen {
                Err(
                    why @ (ArchiveError::Cancelled
                    | ArchiveError::SourceChanged
                    | ArchiveError::LimitExceeded(_)),
                ) => return Err(why),
                other => files.members.push(other.map_err(Box::new)),
            }
            contents.parts.push(Part::stored(header.data));
            by_name.insert(name.to_owned(), part);
            part
        };
        let mut item = header.item(part);
        item.facts.push((
            "Data",
            match files.file(part) {
                Ok(file) => format!("Chosen file: {}", file.path().display()),
                Err(why) => why.to_string(),
            },
        ));
        items.push(item);
    }
    let chosen = files.members.iter().filter(|m| m.is_ok()).count();
    contents.fact("Layout", "GNU thin archive");
    contents.fact(
        "Chosen files",
        format!("{} of {}", chosen, files.members.len()),
    );
    contents.checks.push("Each chosen file must have its recorded size. The archive has no checksums for its members.".into());
    if chosen != files.members.len() {
        contents.warnings.push("A thin archive stores names and sizes. Choose the files beside it to read their contents.".into());
    }
    contents.external = Some(Box::new(files));
    contents.sections.push(Section::Items(items));
    Ok(contents)
}
