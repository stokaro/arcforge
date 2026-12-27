//! What FAT and exFAT have in common: items whose data is in clusters, which
//! an allocation table links. What is wrong with one item is said there, and
//! the others are read.
use super::super::super::index::Ranges;
use super::super::claims::{Claims, SYSTEM};
use super::super::filesystem::{self, Problem, apart};
use super::links::{Links, Run};
use super::{ArchiveError, EntryId, Index, Span, bad};
use std::collections::VecDeque;

/// The owner of the clusters of the top folder.
const TOP: u64 = 1;
/// The owner of the clusters of entry 0.
const FIRST: u64 = 2;

pub(in crate::archive::views::disk) struct Folder {
    pub path: String,
    /// Its own entry in the list. The top folder has none.
    pub id: Option<EntryId>,
    pub areas: Vec<Span>,
}

/// Where the data of one item is, and what is wrong with that. The part before
/// the problem is there.
pub(in crate::archive::views::disk) struct Place {
    runs: Vec<Run>,
    pub areas: Vec<Span>,
    problem: Option<Problem>,
}

pub(in crate::archive::views::disk) struct Tree {
    pub links: Links,
    /// Folders that are not listed yet.
    queue: VecDeque<Folder>,
    claims: Claims,
    /// The clusters of the folders. Each folder is listed once.
    folders: Ranges,
    /// Files whose data is behind the end of the image.
    cut: u64,
    /// The same for a part of a folder.
    cut_folder: bool,
    /// Files whose clusters are wrong.
    broken: u64,
}

impl Tree {
    pub fn new(links: Links) -> Self {
        Self {
            links,
            queue: VecDeque::new(),
            claims: Claims::default(),
            folders: Ranges::default(),
            cut: 0,
            cut_folder: false,
            broken: 0,
        }
    }

    /// Find the clusters of an item of `size` bytes, or of one that ends with
    /// its chain. With `row` they follow each other, and no table says so.
    pub fn place(
        &mut self,
        ix: &mut Index<'_>,
        first: u64,
        size: Option<u64>,
        row: bool,
    ) -> Result<Place, ArchiveError> {
        let mut runs = Vec::new();
        let need = size.map(|size| size.div_ceil(self.links.unit));
        let found = match need {
            Some(0) => Ok(()),
            Some(count) if row => self.links.row(first, count).map(|run| runs.push(run)),
            _ => self.links.follow(ix, first, need, &mut runs),
        };
        let problem = apart(found)?.err();
        Ok(Place {
            areas: self.links.spans(&runs, size),
            runs,
            problem,
        })
    }

    /// Why the first `used` bytes of a file cannot be read, if so.
    pub fn loss(&mut self, place: &Place, used: u64) -> Option<Problem> {
        if place.problem.is_some() {
            self.broken += 1;
            return place.problem.clone();
        }
        let mut left = used;
        for area in &place.areas {
            let len = area.len.min(left);
            left -= len;
            if len != 0 && area.at + len > self.links.end {
                self.cut += 1;
                return Some(Problem {
                    reason: "The image ends before the end of this file.".into(),
                    damaged: true,
                });
            }
        }
        None
    }

    /// Give clusters to what the volume keeps for itself.
    pub fn keep(&mut self, ix: &mut Index<'_>, place: &Place) -> Result<(), ArchiveError> {
        self.claim(ix, &place.runs, SYSTEM)
    }

    fn claim(&mut self, ix: &mut Index<'_>, runs: &[Run], owner: u64) -> Result<(), ArchiveError> {
        for &(first, count) in runs {
            self.claims.take(ix, first, count, owner)?;
        }
        Ok(())
    }

    /// Start with the top folder, which can have a place without clusters.
    pub fn top(&mut self, ix: &mut Index<'_>, place: Place) -> Result<(), ArchiveError> {
        if let Some(problem) = &place.problem {
            if place.runs.is_empty() {
                return Err(bad("the volume has no top folder"));
            }
            filesystem::damaged_folder(ix, "", None, clause(problem));
        }
        self.start(ix, &place.runs, place.areas)
    }

    /// The same for a top folder that has a place without clusters.
    pub fn top_at(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        self.start(ix, &[], vec![area])
    }

    fn start(
        &mut self,
        ix: &mut Index<'_>,
        runs: &[Run],
        areas: Vec<Span>,
    ) -> Result<(), ArchiveError> {
        if areas.first().is_none_or(|area| area.at >= self.links.end) {
            return Err(bad("the image ends before the list of its files"));
        }
        self.claim(ix, runs, TOP)?;
        self.once(runs);
        self.queue(ix, String::new(), None, areas)
    }

    /// Whether no other folder has these clusters.
    fn once(&mut self, runs: &[Run]) -> bool {
        runs.iter().fold(true, |free, &(at, len)| {
            self.folders.add(Span { at, len }).is_ok() && free
        })
    }

    fn queue(
        &mut self,
        ix: &mut Index<'_>,
        path: String,
        id: Option<EntryId>,
        areas: Vec<Span>,
    ) -> Result<(), ArchiveError> {
        ix.retain(128 + path.len() as u64)?;
        self.queue.push_back(Folder { path, id, areas });
        Ok(())
    }

    /// Entry `id` was listed and has its data at `place`.
    pub fn file(
        &mut self,
        ix: &mut Index<'_>,
        id: EntryId,
        place: &Place,
    ) -> Result<(), ArchiveError> {
        self.claim(ix, &place.runs, id + FIRST)
    }

    /// The same for a folder, which is to be listed, too.
    pub fn folder(
        &mut self,
        ix: &mut Index<'_>,
        id: EntryId,
        path: String,
        place: Place,
    ) -> Result<(), ArchiveError> {
        self.claim(ix, &place.runs, id + FIRST)?;
        if let Some(problem) = &place.problem {
            filesystem::damaged_folder(ix, &path, Some(id), clause(problem));
        }
        if !self.once(&place.runs) {
            let reason = "its clusters belong to another folder as well";
            filesystem::damaged_folder(ix, &path, Some(id), reason);
        } else if !place.runs.is_empty() {
            self.queue(ix, path, Some(id), place.areas)?;
        }
        Ok(())
    }

    /// The next folder to list.
    pub fn next(&mut self, ix: &mut Index<'_>) -> Option<Folder> {
        let folder = self.queue.pop_front()?;
        ix.release(128 + folder.path.len() as u64);
        Some(folder)
    }

    /// Give the 32-byte records of a folder to `take` with their places, until
    /// it returns `false`. What cannot be read of the folder is said there.
    pub fn records(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder,
        mut take: impl FnMut(&mut Self, &mut Index<'_>, u64, &[u8; 32]) -> Result<bool, ArchiveError>,
    ) -> Result<(), ArchiveError> {
        for span in &folder.areas {
            let mut start = 0;
            while start < span.len {
                let run = span.part(start, (span.len - start).min(4096))?;
                start += run.len;
                let data = if run.end() > self.links.end {
                    self.cut_folder = true;
                    Err(Problem::unsupported("the image ends before its end"))
                } else {
                    apart(ix.read(run))?
                };
                let data = match data {
                    Ok(data) => data,
                    Err(problem) => {
                        let reason = clause(&problem);
                        filesystem::damaged_folder(ix, &folder.path, folder.id, reason);
                        return Ok(());
                    }
                };
                for (i, record) in data.as_chunks::<32>().0.iter().enumerate() {
                    if !take(self, ix, run.at + 32 * i as u64, record)? {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// The entries that have clusters for which `check` says `false`. It is
    /// called in the order of the clusters.
    pub fn entries_without(
        &self,
        ix: &mut Index<'_>,
        mut check: impl FnMut(&mut Index<'_>, Run) -> Result<bool, ArchiveError>,
    ) -> Result<Vec<EntryId>, ArchiveError> {
        let mut found = Vec::new();
        for (first, end, owner) in self.claims.ranges() {
            if (FIRST..FIRST + ix.count()).contains(&owner) && !check(ix, (first, end - first))? {
                found.push(owner - FIRST);
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Say what is true for the volume and not only for one item. `volume` is
    /// the end of the volume.
    pub fn report(self, ix: &mut Index<'_>, volume: u64) -> Result<(), ArchiveError> {
        let files = |count: u64| if count == 1 { "file" } else { "files" };
        if self.cut != 0 {
            ix.damaged(format!(
                "The disk image ends before the data of {} {}.",
                self.cut,
                files(self.cut)
            ));
        } else if volume > self.links.end && !self.cut_folder {
            ix.warnings.push("The disk image is shorter than its volume. The part that is missing has no data of a listed file.".into());
        }
        if self.broken != 0 {
            ix.damaged(format!(
                "The clusters of {} {} are wrong in the allocation table.",
                self.broken,
                files(self.broken)
            ));
        }
        if self.links.differ {
            ix.note("The copies of the allocation table are not the same. ArcForge reads the first one, as other systems do.".into());
        }
        let count = ix.count();
        let room = count * size_of::<(EntryId, u64)>() as u64;
        ix.with_list(room, |ix| {
            let items: Vec<_> = (0..count).map(|id| (id, id + FIRST)).collect();
            self.claims.mark(ix, &items, TOP, "clusters")
        })
    }
}

/// The reason of a problem as a part of a sentence.
pub(in crate::archive::views::disk) fn clause(problem: &Problem) -> &str {
    let reason = problem.reason.trim_start_matches("Damaged: ");
    reason.trim_end_matches('.')
}

/// Say what the volume records about its own state. None of it stops the
/// reader: every item is checked when it is read.
pub(in crate::archive::views::disk) fn state(ix: &mut Index<'_>, dirty: bool, errors: bool) {
    let mut text = Vec::new();
    if dirty {
        text.push("Not unmounted cleanly. Files and folders that changed last can be incomplete, and a file can have the data of another file.");
    }
    if errors {
        text.push("The system that used the volume had errors when it read or wrote it, so a part of the medium can be bad.");
    }
    if text.is_empty() {
        ix.fact("State", "Clean");
        return;
    }
    let text = text.join(" ");
    ix.note(text.clone());
    ix.fact("State", text);
}
