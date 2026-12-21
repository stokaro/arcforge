//! Merge sorted runs for an unusually wide folder or a large set of link
//! targets. The ordinary case is a single in-memory sort. On disk, keep at
//! most one run of each size and read only two input pages at a time.
use serde::{Serialize, de::DeserializeOwned};

use super::tape::{Tape, page_size};
use super::{ArchiveError, CancellationToken};

pub(super) trait Row: Ord + Serialize + DeserializeOwned {
    fn heap(&self) -> usize;
}

pub(super) struct Sorted<T> {
    batch: Vec<T>,
    bytes: usize,
    runs: Vec<Option<Tape<T>>>,
}

impl<T: Row> Sorted<T> {
    pub(super) fn new() -> Self {
        Self {
            batch: Vec::new(),
            bytes: 0,
            runs: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, row: T, cancel: &CancellationToken) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.bytes = self.bytes.saturating_add(size_of::<T>() + row.heap());
        self.batch.push(row);
        if self.bytes >= page_size() {
            self.flush(cancel)?;
        }
        Ok(())
    }

    fn flush(&mut self, cancel: &CancellationToken) -> Result<(), ArchiveError> {
        self.batch.sort_unstable();
        let mut run = Tape::new();
        for row in self.batch.drain(..) {
            let heap = row.heap();
            run.push(row, heap)?;
        }
        self.bytes = 0;
        run.finish_run()?;
        for slot in &mut self.runs {
            let Some(left) = slot.take() else {
                *slot = Some(run);
                return Ok(());
            };
            run = merge(left, run, cancel)?;
        }
        self.runs.push(Some(run));
        Ok(())
    }

    pub(super) fn finish(mut self, cancel: &CancellationToken) -> Result<Tape<T>, ArchiveError> {
        cancel.check()?;
        if self.runs.is_empty() {
            self.batch.sort_unstable();
            let mut rows = Tape::new();
            for row in self.batch {
                let heap = row.heap();
                rows.push(row, heap)?;
            }
            return Ok(rows);
        }
        if !self.batch.is_empty() {
            self.flush(cancel)?;
        }
        let mut runs = self.runs.into_iter().flatten();
        let mut result = runs.next().expect("at least one run");
        for next in runs {
            result = merge(result, next, cancel)?;
        }
        Ok(result)
    }
}

fn merge<T: Row>(
    left: Tape<T>,
    right: Tape<T>,
    cancel: &CancellationToken,
) -> Result<Tape<T>, ArchiveError> {
    let (mut a, mut b) = (left.rows()?, right.rows()?);
    let mut x = a.next().transpose()?;
    let mut y = b.next().transpose()?;
    let mut result = Tape::new();
    loop {
        cancel.check()?;
        let row = match (x.take(), y.take()) {
            (None, None) => break,
            (Some(l), Some(r)) if r < l => {
                x = Some(l);
                y = b.next().transpose()?;
                r
            }
            (Some(l), r) => {
                x = a.next().transpose()?;
                y = r;
                l
            }
            (None, Some(r)) => {
                y = b.next().transpose()?;
                r
            }
        };
        let heap = row.heap();
        result.push(row, heap)?;
    }
    result.finish_run()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::inputs::tape::with_small_pages;

    impl Row for u32 {
        fn heap(&self) -> usize {
            0
        }
    }

    #[test]
    fn runs_merge_in_order_with_ties_and_a_short_final_run() {
        with_small_pages(|| {
            let cancel = CancellationToken::new();
            let mut values = Sorted::new();
            for n in [8, 1, 7, 3, 5, 3, 5, 2, 0, 8, 2] {
                values.push(n, &cancel).unwrap();
            }
            let sorted = values
                .finish(&cancel)
                .unwrap()
                .rows()
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(sorted, [0, 1, 2, 2, 3, 3, 5, 5, 7, 8, 8]);
        });
    }
}
