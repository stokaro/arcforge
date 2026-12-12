//! A filter for files and folders on disk, before they go into an archive.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;

use super::super::inputs::{InputAction, InputSkip, KeepReason, PlannedInput};
use super::super::{ArchiveError, CancellationToken};
use super::evaluate::{Candidate, Verdict, evaluate};
use super::program::{FilterClock, FilterProgram};
use super::{FilterKind, gitignore, missing};

/// What an archive does not get from the selected files and folders.
///
/// The rules see the path a file gets in the archive. A folder is added when
/// the rules take it or something in it, so the files keep their folders.
/// Synchronize does not delete what the filter leaves out: the archive's copy
/// of a file that is not compared stays.
#[derive(Debug)]
pub struct InputFilter {
    pub program: Option<FilterProgram>,
    pub clock: FilterClock,
    /// Leave out what Git ignores: `.git` itself, and what the `.gitignore`
    /// files of the selected folders name. In a Git repository those of the
    /// folders above the selection count too, up to the repository's root.
    /// What is selected goes in itself, whatever the files say about it.
    pub gitignore: bool,
}

impl InputFilter {
    /// Take out of the plan `items` what the filter leaves out. `roots` are
    /// the selected paths; for Synchronize that is the one folder whose
    /// contents go into the archive folder `synchronized`.
    pub(in super::super) fn apply(
        &self,
        items: &mut [PlannedInput],
        roots: &[PathBuf],
        synchronized: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let mut left_out = vec![false; items.len()];
        if self.gitignore {
            left_out = gitignore::ignored(items, roots, synchronized, cancel)?;
            for (item, &ignored) in items.iter_mut().zip(&left_out) {
                if ignored {
                    leave_out(item, InputSkip::Ignored);
                }
            }
            keep_folders_of_kept(items, &left_out);
        }
        let Some(program) = &self.program else {
            return Ok(());
        };
        // Folders the plan makes on the way to the destination, and inputs
        // that do not exist, are not the filter's business.
        let judged: Vec<usize> = (0..items.len())
            .filter(|&index| {
                let item = &items[index];
                let destination = item.source.is_none() && item.action == InputAction::Add;
                let gone = matches!(
                    item.action,
                    InputAction::Skip {
                        reason: InputSkip::Missing
                    }
                );
                !left_out[index] && !destination && !gone
            })
            .collect();
        let mut candidates = Vec::with_capacity(judged.len());
        // A folder that was not read may hold anything.
        let mut unread = Vec::new();
        for &index in &judged {
            cancel.check()?;
            let item = &items[index];
            let skipped = matches!(item.action, InputAction::Skip { .. });
            if skipped && item.directory {
                unread.push(Candidate {
                    path: Cow::Owned(format!("{}?", item.path)),
                    named: false,
                    kind: FilterKind::Special,
                    size: None,
                    modified: Default::default(),
                });
            }
            candidates.push(Candidate {
                path: Cow::Borrowed(&item.path),
                named: !matches!(
                    item.action,
                    InputAction::Skip {
                        reason: InputSkip::NameNotUnicode
                    }
                ),
                kind: match &item.action {
                    _ if item.directory => FilterKind::Folder,
                    InputAction::Skip {
                        reason: InputSkip::Link,
                    } => FilterKind::Link,
                    InputAction::Skip {
                        reason: InputSkip::Special,
                    } => FilterKind::Special,
                    _ => FilterKind::File,
                },
                size: (!skipped || item.size > 0).then_some(item.size),
                modified: item.modified_time(),
            });
        }
        candidates.extend(unread);
        let verdicts = evaluate(program, &self.clock, &candidates, cancel)?.verdicts;
        drop(candidates);
        // From the last item to the first, so what a folder holds is settled
        // before the folder.
        let mut parents = HashSet::new();
        for (&index, &verdict) in judged.iter().zip(&verdicts).rev() {
            cancel.check()?;
            let item = &mut items[index];
            if item.source.is_none() {
                if !verdict.taken() && matches!(item.action, InputAction::Delete { .. }) {
                    item.leave_out(InputAction::Keep {
                        reason: KeepReason::Filtered,
                    });
                }
                continue;
            }
            let writes = matches!(
                item.action,
                InputAction::Add | InputAction::Replace { .. } | InputAction::Merge
            );
            let stays = match verdict {
                Verdict::Matched | Verdict::Inside(_) | Verdict::Partial => true,
                _ if item.directory && parents.contains(item.path.as_str()) => true,
                Verdict::Unmatched | Verdict::Excluded => false,
                // What was not going to be added anyway keeps its reason.
                Verdict::Undecided(_) if !writes => true,
                Verdict::Undecided(bits) => {
                    item.leave_out(InputAction::Skip {
                        reason: InputSkip::FilterUndecided {
                            missing: missing(bits),
                        },
                    });
                    continue;
                }
            };
            if !stays {
                leave_out(item, InputSkip::Filtered);
            } else if writes {
                let path = item.path.trim_end_matches('/');
                if let Some((parent, _)) = path.rsplit_once('/') {
                    parents.insert(format!("{parent}/"));
                }
            }
        }
        Ok(())
    }
}

/// Keep the record of each folder that Synchronize would delete around an
/// item in `left_out`, as the rules do: a folder goes only whole.
fn keep_folders_of_kept(items: &mut [PlannedInput], left_out: &[bool]) {
    let mut folders = HashSet::new();
    for (item, _) in items.iter().zip(left_out).filter(|(item, out)| {
        **out && item.source.is_none() && matches!(item.action, InputAction::Keep { .. })
    }) {
        let mut path = item.path.trim_end_matches('/');
        while let Some((parent, _)) = path.rsplit_once('/') {
            if !folders.insert(parent.to_owned()) {
                break;
            }
            path = parent;
        }
    }
    for item in items {
        if item.source.is_none()
            && matches!(item.action, InputAction::Delete { .. })
            && item.directory
            && folders.contains(item.path.trim_end_matches('/'))
        {
            item.leave_out(InputAction::Keep {
                reason: KeepReason::Filtered,
            });
        }
    }
}

fn leave_out(item: &mut PlannedInput, reason: InputSkip) {
    if item.source.is_some() {
        item.leave_out(InputAction::Skip { reason });
    } else if matches!(item.action, InputAction::Delete { .. }) {
        item.leave_out(InputAction::Keep {
            reason: KeepReason::Filtered,
        });
    }
}
