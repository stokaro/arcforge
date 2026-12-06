//! The memory a decoder takes: the dictionary or window of a compressed
//! stream (XZ, LZMA, lzip, Zstandard), a 7z block's or RAR file's
//! dictionary, or a decoded 7z header
//! ([decision](../../../../docs/decisions/decoder-memory.md)).
//!
//! No fixed number bounds work the user starts. A decoder takes what the
//! data needs: the declared dictionary or window, or the payload's size
//! where that is smaller and known, since a window never holds more than
//! the data decoded so far. That need is checked before anything is
//! allocated for it, against the physical memory available at the time.
//! A need past it is refused with [`ArchiveError::MemoryNeeded`], which
//! names the amount: the desktop asks once and goes on, the command line
//! takes `--max-memory-bytes`. Background work keeps a fixed bound. A
//! format can also ask before a large need that fits: RAR reads a
//! dictionary over 4 GiB only when the user allows it
//! ([`DecoderMemory::check_asking_past`]).

use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::ArchiveError;

/// The most a decoder takes in work the user did not start, such as an
/// automatic preview. Work the user starts takes up to this much without
/// a check of available memory too: background work takes it unasked.
pub const BACKGROUND_DECODER_MEMORY: u64 = 256 * 1024 * 1024;

/// What a decoder may take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecoderMemory {
    /// Work the user did not start: at most this many bytes.
    Background(u64),
    /// Work the user started: what it needs, while that fits in the
    /// physical memory available when the decoder starts or the user has
    /// agreed to it ([`confirm`]).
    Available,
    /// The user's own bound, such as `--max-memory-bytes`: at most this
    /// many bytes, whatever is available.
    Allowed(u64),
}

/// The bound a decoder's need passed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryLimit {
    /// The bound of background work; work the user starts can take more.
    Background { bytes: u64 },
    /// The physical memory available when the decoder was to start.
    Available { bytes: u64 },
    /// The bound the user set.
    Allowed { bytes: u64 },
    /// The most the format's decoder takes before the user agrees, however
    /// much memory is available: RAR reads a dictionary over 4 GiB only
    /// when the user allows it, as RAR's `-md` does. Work the user starts
    /// can take more once the user agrees.
    Unasked { bytes: u64 },
}

impl DecoderMemory {
    /// Whether a decoder may take `needed` bytes. The refusal names the
    /// need and the bound it passed.
    pub fn check(self, needed: u64) -> Result<(), ArchiveError> {
        match self.limit_for(needed) {
            None => Ok(()),
            Some(limit) => Err(ArchiveError::MemoryNeeded { needed, limit }),
        }
    }

    /// The bound `needed` bytes pass, or `None` when a decoder may take
    /// them. Measures available memory only for a need larger than what
    /// background work takes and what the user agreed to.
    pub(crate) fn limit_for(self, needed: u64) -> Option<MemoryLimit> {
        match self {
            Self::Background(bytes) => {
                (needed > bytes).then_some(MemoryLimit::Background { bytes })
            }
            Self::Allowed(bytes) => (needed > bytes).then_some(MemoryLimit::Allowed { bytes }),
            Self::Available if needed > confirmed().max(BACKGROUND_DECODER_MEMORY) => {
                available_memory()
                    .filter(|&bytes| needed > bytes)
                    .map(|bytes| MemoryLimit::Available { bytes })
            }
            Self::Available => None,
        }
    }

    /// [`check`](Self::check), and in work the user starts, a need past
    /// `unasked` bytes only once the user has agreed to it ([`confirm`]),
    /// however much memory is available. The user's own bound and
    /// background work are checked as by `check`: `--max-memory-bytes`
    /// allows a need up to it, as RAR's `-md` does.
    pub fn check_asking_past(self, needed: u64, unasked: u64) -> Result<(), ArchiveError> {
        self.check(needed)?;
        match past_unasked(self, needed, unasked, confirmed()) {
            None => Ok(()),
            Some(limit) => Err(ArchiveError::MemoryNeeded { needed, limit }),
        }
    }

    /// The most [`check`](Self::check) passes, for a library that compares
    /// a declared amount itself. Measures available memory once.
    pub(crate) fn allowance(self) -> u64 {
        match self {
            Self::Background(bytes) | Self::Allowed(bytes) => bytes,
            Self::Available => available_memory()
                .unwrap_or(u64::MAX)
                .max(confirmed())
                .max(BACKGROUND_DECODER_MEMORY),
        }
    }

    /// The bound to name for a need a library refused against
    /// [`allowance`](Self::allowance).
    pub(crate) fn refusal(self, needed: u64) -> MemoryLimit {
        self.limit_for(needed).unwrap_or(match self {
            Self::Background(bytes) => MemoryLimit::Background { bytes },
            Self::Allowed(bytes) => MemoryLimit::Allowed { bytes },
            Self::Available => MemoryLimit::Available {
                bytes: available_memory().unwrap_or(0),
            },
        })
    }
}

/// The bound a need passes in work the user starts that has not agreed to
/// `needed` bytes, when the format asks past `unasked`.
fn past_unasked(
    memory: DecoderMemory,
    needed: u64,
    unasked: u64,
    confirmed: u64,
) -> Option<MemoryLimit> {
    (memory == DecoderMemory::Available && needed > unasked && needed > confirmed)
        .then_some(MemoryLimit::Unasked { bytes: unasked })
}

/// `bytes` as the messages about memory name it, such as "1.5 GiB".
pub fn memory_label(bytes: u64) -> String {
    super::free_space::size_label(bytes)
}

/// What the user has agreed decoders may take in this run, past the
/// memory available when they were asked.
static CONFIRMED: AtomicU64 = AtomicU64::new(0);

/// Let decoders of work the user starts take up to `bytes` for the rest
/// of the run, after the user agreed to it: the desktop asks once, names
/// the amount, and does not ask again for as much or less.
pub fn confirm(bytes: u64) {
    CONFIRMED.fetch_max(bytes, Ordering::Relaxed);
}

fn confirmed() -> u64 {
    CONFIRMED.load(Ordering::Relaxed)
}

/// The physical memory this process can take now, as the platform
/// measures it; `None` where it does not say.
pub fn available_memory() -> Option<u64> {
    #[cfg(test)]
    if let Some(bytes) = test_memory::get() {
        return Some(bytes);
    }
    arcforge_platform_fs::available_memory()
}

/// Tests set the available memory that checks on this thread see.
#[cfg(test)]
pub(crate) mod test_memory {
    use std::cell::Cell;

    thread_local! {
        static AVAILABLE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    pub(crate) fn get() -> Option<u64> {
        AVAILABLE.with(Cell::get)
    }

    /// Report `bytes` available until the guard is dropped.
    pub(crate) fn set(bytes: u64) -> Reset {
        AVAILABLE.with(|cell| cell.set(Some(bytes)));
        Reset
    }

    pub(crate) struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            AVAILABLE.with(|cell| cell.set(None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn work_the_user_starts_takes_what_is_available_and_names_a_larger_need() {
        let _available = test_memory::set(512 * MIB);
        assert_eq!(DecoderMemory::Available.check(512 * MIB), Ok(()));
        assert_eq!(
            DecoderMemory::Available.check(1536 * MIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 1536 * MIB,
                limit: MemoryLimit::Available { bytes: 512 * MIB },
            })
        );
        assert_eq!(DecoderMemory::Available.allowance(), 512 * MIB);
        // As much as background work takes is never asked about.
        let _available = test_memory::set(MIB);
        assert_eq!(
            DecoderMemory::Available.check(BACKGROUND_DECODER_MEMORY),
            Ok(())
        );
    }

    /// The amount agreed to is global to the run, so it stays below what
    /// the other tests here see available.
    #[test]
    fn what_the_user_agreed_to_is_not_asked_about_again() {
        let _available = test_memory::set(270 * MIB);
        confirm(300 * MIB);
        assert_eq!(DecoderMemory::Available.check(300 * MIB), Ok(()));
        assert!(DecoderMemory::Available.check(301 * MIB).is_err());
        // The user's own bound and background work do not change.
        assert!(DecoderMemory::Allowed(MIB).check(300 * MIB).is_err());
        assert!(DecoderMemory::Background(MIB).check(300 * MIB).is_err());
    }

    /// A need past what the format reads unasked is asked about even when
    /// the memory is there, until the user agrees to that much; the user's
    /// own bound allows it, and background work keeps its bound.
    #[test]
    fn a_need_past_what_is_read_unasked_waits_for_the_user() {
        const GIB: u64 = 1024 * MIB;
        let _available = test_memory::set(u64::MAX);
        let unasked = MemoryLimit::Unasked { bytes: 4 * GIB };
        assert_eq!(
            DecoderMemory::Available.check_asking_past(5 * GIB, 4 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: unasked,
            })
        );
        assert_eq!(
            DecoderMemory::Available.check_asking_past(4 * GIB, 4 * GIB),
            Ok(())
        );
        // Agreeing to as much or more lets it go on; less does not. The
        // run's agreement is global, so the cases use the function itself.
        assert_eq!(
            past_unasked(DecoderMemory::Available, 5 * GIB, 4 * GIB, 5 * GIB),
            None
        );
        assert_eq!(
            past_unasked(DecoderMemory::Available, 5 * GIB, 4 * GIB, 5 * GIB - 1),
            Some(unasked)
        );
        assert_eq!(
            DecoderMemory::Allowed(5 * GIB).check_asking_past(5 * GIB, 4 * GIB),
            Ok(())
        );
        assert_eq!(
            DecoderMemory::Allowed(5 * GIB - 1).check_asking_past(5 * GIB, 4 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: MemoryLimit::Allowed { bytes: 5 * GIB - 1 },
            })
        );
        assert_eq!(
            DecoderMemory::Background(BACKGROUND_DECODER_MEMORY)
                .check_asking_past(5 * GIB, 4 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: MemoryLimit::Background {
                    bytes: BACKGROUND_DECODER_MEMORY
                },
            })
        );
        // Less memory available than the need names what is available.
        let _available = test_memory::set(GIB);
        assert_eq!(
            DecoderMemory::Available.check_asking_past(5 * GIB, 4 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: MemoryLimit::Available { bytes: GIB },
            })
        );
    }

    #[test]
    fn background_work_and_the_users_bound_are_fixed() {
        let _available = test_memory::set(u64::MAX);
        assert_eq!(
            DecoderMemory::Background(BACKGROUND_DECODER_MEMORY).check(300 * MIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 300 * MIB,
                limit: MemoryLimit::Background {
                    bytes: BACKGROUND_DECODER_MEMORY
                },
            })
        );
        assert_eq!(DecoderMemory::Allowed(MIB).check(MIB), Ok(()));
        assert_eq!(
            DecoderMemory::Allowed(MIB).check(MIB + 1),
            Err(ArchiveError::MemoryNeeded {
                needed: MIB + 1,
                limit: MemoryLimit::Allowed { bytes: MIB },
            })
        );
    }
}
