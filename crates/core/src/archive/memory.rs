//! The memory a decoder takes: the dictionary or window of a compressed
//! stream (XZ, LZMA, lzip, Zstandard), a 7z block's or RAR file's
//! dictionary, or a decoded 7z header
//! ([decision](../../../../docs/decisions/decoder-memory.md)).
//!
//! No fixed number bounds work the user starts. A decoder takes what the
//! data needs, as its library allocates it: the declared dictionary or
//! window, or less where the payload's size is known and smaller. That
//! need is checked before anything is allocated for it, against the
//! physical memory available at the time. A need past it is refused with
//! [`ArchiveError::MemoryNeeded`], which names the amount: the desktop asks
//! once for the document and goes on, the command line takes
//! `--max-memory-bytes`. Background work keeps a fixed bound. A format can
//! also ask before a large need that fits: RAR reads a dictionary over
//! 4 GiB only when the user allows it
//! ([`DecoderMemory::check_asking_past`]).

use serde::Serialize;

use super::ArchiveError;

/// The most a decoder takes in work the user did not start, such as an
/// automatic preview. Work the user starts takes up to this much without
/// a check of available memory too: background work takes it unasked.
pub const BACKGROUND_DECODER_MEMORY: u64 = 256 * 1024 * 1024;

/// How much a need can grow before the memory available is measured again.
#[cfg(not(arcforge_variant = "unpacker-free"))]
const STEP: u64 = 16 * 1024 * 1024;

/// What a decoder may take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecoderMemory {
    /// Work the user did not start: at most this many bytes.
    Background(u64),
    /// Work the user started: what it needs, while that fits in the
    /// physical memory available when the decoder starts.
    Available,
    /// Work the user started on a document whose decoders the user agreed
    /// may take this many bytes, after a refusal named the amount: a need
    /// up to it passes whatever is available, a larger one is measured as
    /// for [`Available`](Self::Available). The desktop keeps the amount
    /// with the document it was asked for; nothing else sees it.
    Agreed(u64),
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
    /// The platform did not say how much memory is available, so work the
    /// user started takes no more than `bytes` without the user's word:
    /// what it takes unmeasured, or what the user agreed to.
    Unmeasured { bytes: u64 },
    /// The bound the user set.
    Allowed { bytes: u64 },
    /// The most the format's decoder takes before the user agrees, however
    /// much memory is available: RAR reads a dictionary over 4 GiB only
    /// when the user allows it, as RAR's `-md` does. Work the user starts
    /// can take more once the user agrees.
    Unasked { bytes: u64 },
}

impl MemoryLimit {
    /// Whether the user can let the work go on: the memory available, what
    /// could not be measured, or what the format reads unasked. A bound the
    /// user set, or background work's, is not asked about.
    pub fn asks(self) -> bool {
        matches!(
            self,
            Self::Available { .. } | Self::Unmeasured { .. } | Self::Unasked { .. }
        )
    }

    /// The bound, in bytes.
    pub fn bytes(self) -> u64 {
        match self {
            Self::Background { bytes }
            | Self::Available { bytes }
            | Self::Unmeasured { bytes }
            | Self::Allowed { bytes }
            | Self::Unasked { bytes } => bytes,
        }
    }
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

    /// [`check`](Self::check) for a need that grows by small amounts, as that
    /// of a long list does. Measuring reads files of the system, so the memory
    /// available is measured again only after the need has grown by
    /// [`STEP`]. `measured` has the need up to which that is not necessary.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    pub(crate) fn check_growing(self, needed: u64, measured: &mut u64) -> Result<(), ArchiveError> {
        if needed <= *measured {
            return Ok(());
        }
        self.check(needed)?;
        if self.unmeasured().is_some_and(|free| needed > free) {
            *measured = needed.saturating_add(STEP);
        }
        Ok(())
    }

    /// What work the user started takes without measuring: what background
    /// work takes, or what the user agreed to when that is more.
    fn unmeasured(self) -> Option<u64> {
        match self {
            Self::Available => Some(BACKGROUND_DECODER_MEMORY),
            Self::Agreed(bytes) => Some(bytes.max(BACKGROUND_DECODER_MEMORY)),
            Self::Background(_) | Self::Allowed(_) => None,
        }
    }

    /// The bound `needed` bytes pass, or `None` when a decoder may take
    /// them. Measures available memory only for a need larger than what
    /// background work takes and what the user agreed to. When the
    /// platform does not say what is available, a larger need is refused
    /// as [`MemoryLimit::Unmeasured`], so the user decides.
    pub(crate) fn limit_for(self, needed: u64) -> Option<MemoryLimit> {
        match self {
            Self::Background(bytes) => {
                (needed > bytes).then_some(MemoryLimit::Background { bytes })
            }
            Self::Allowed(bytes) => (needed > bytes).then_some(MemoryLimit::Allowed { bytes }),
            Self::Available | Self::Agreed(_) => {
                let unmeasured = self.unmeasured().unwrap_or(BACKGROUND_DECODER_MEMORY);
                if needed <= unmeasured {
                    return None;
                }
                match available_memory() {
                    Some(bytes) => (needed > bytes).then_some(MemoryLimit::Available { bytes }),
                    None => Some(MemoryLimit::Unmeasured { bytes: unmeasured }),
                }
            }
        }
    }

    /// [`check`](Self::check), and in work the user starts, a need past
    /// `unasked` bytes only once the user has agreed to that much for the
    /// document ([`Agreed`](Self::Agreed)), however much memory is
    /// available. The user's own bound and background work are checked as
    /// by `check`: `--max-memory-bytes` allows a need up to it, as RAR's
    /// `-md` does.
    pub fn check_asking_past(self, needed: u64, unasked: u64) -> Result<(), ArchiveError> {
        self.check(needed)?;
        match past_unasked(self, needed, unasked) {
            None => Ok(()),
            Some(limit) => Err(ArchiveError::MemoryNeeded { needed, limit }),
        }
    }

    /// The most [`check`](Self::check) passes, for a library that compares
    /// a declared amount itself. Measures available memory once; when it
    /// cannot be measured, what is taken unmeasured.
    pub(crate) fn allowance(self) -> u64 {
        match self {
            Self::Background(bytes) | Self::Allowed(bytes) => bytes,
            Self::Available | Self::Agreed(_) => {
                let unmeasured = self.unmeasured().unwrap_or(BACKGROUND_DECODER_MEMORY);
                available_memory().map_or(unmeasured, |bytes| bytes.max(unmeasured))
            }
        }
    }

    /// The bound to name for a need a library refused against
    /// [`allowance`](Self::allowance).
    pub(crate) fn refusal(self, needed: u64) -> MemoryLimit {
        self.limit_for(needed).unwrap_or(match self {
            Self::Background(bytes) => MemoryLimit::Background { bytes },
            Self::Allowed(bytes) => MemoryLimit::Allowed { bytes },
            Self::Available | Self::Agreed(_) => {
                let unmeasured = self.unmeasured().unwrap_or(BACKGROUND_DECODER_MEMORY);
                available_memory().map_or(MemoryLimit::Unmeasured { bytes: unmeasured }, |bytes| {
                    MemoryLimit::Available { bytes }
                })
            }
        })
    }
}

/// The bound a need passes in work the user starts that has not agreed to
/// `needed` bytes, when the format asks past `unasked`.
fn past_unasked(memory: DecoderMemory, needed: u64, unasked: u64) -> Option<MemoryLimit> {
    let agreed = match memory {
        DecoderMemory::Available => 0,
        DecoderMemory::Agreed(bytes) => bytes,
        DecoderMemory::Background(_) | DecoderMemory::Allowed(_) => return None,
    };
    (needed > unasked && needed > agreed).then_some(MemoryLimit::Unasked { bytes: unasked })
}

/// `bytes` as the messages about memory name it, such as "1.5 GiB".
pub fn memory_label(bytes: u64) -> String {
    super::free_space::size_label(bytes)
}

/// A need and the bound it passed, as a message names them side by side:
/// as [`memory_label`] names each, with the bytes added when both would
/// read the same, as a need of 4,308,598,784 bytes past 4 GiB would.
pub fn memory_labels(needed: u64, bound: u64) -> (String, String) {
    let (need, limit) = (memory_label(needed), memory_label(bound));
    let reads = |label: &str| label.replace(".0 ", " ");
    if needed == bound || reads(&need) != reads(&limit) {
        return (need, limit);
    }
    (
        super::free_space::size_with_bytes(needed),
        super::free_space::size_with_bytes(bound),
    )
}

/// The physical memory this process can take now, as the platform
/// measures it; `None` where it does not say.
pub fn available_memory() -> Option<u64> {
    #[cfg(test)]
    if let Some(bytes) = test_memory::get() {
        test_memory::count();
        return bytes;
    }
    #[cfg(feature = "native-capture")]
    if let Some(bytes) = capture_memory::get() {
        return Some(bytes);
    }
    arcforge_platform_fs::available_memory()
}

/// Maintainer captures only: the memory available that every check in the
/// process sees, so a capture shows the memory alerts whatever the machine
/// has. Packages never enable the feature.
#[cfg(feature = "native-capture")]
pub mod capture_memory {
    use std::sync::atomic::{AtomicU64, Ordering};

    /// No amount set: the platform measures.
    const MEASURED: u64 = u64::MAX;

    static AVAILABLE: AtomicU64 = AtomicU64::new(MEASURED);

    /// Report `bytes` available from now on, or with `None`, what the
    /// platform measures again.
    pub fn set(bytes: Option<u64>) {
        AVAILABLE.store(bytes.unwrap_or(MEASURED), Ordering::Relaxed);
    }

    pub(super) fn get() -> Option<u64> {
        let bytes = AVAILABLE.load(Ordering::Relaxed);
        (bytes != MEASURED).then_some(bytes)
    }
}

/// Tests set the available memory that checks on this thread see.
#[cfg(test)]
pub(crate) mod test_memory {
    use std::cell::Cell;

    thread_local! {
        static AVAILABLE: Cell<Option<Option<u64>>> = const { Cell::new(None) };
        static MEASURED: Cell<u64> = const { Cell::new(0) };
    }

    pub(crate) fn get() -> Option<Option<u64>> {
        AVAILABLE.with(Cell::get)
    }

    pub(super) fn count() {
        MEASURED.with(|cell| cell.set(cell.get() + 1));
    }

    /// How many times the memory set here was measured on this thread.
    pub(crate) fn measured() -> u64 {
        MEASURED.with(Cell::get)
    }

    /// Report `bytes` available until the guard is dropped.
    pub(crate) fn set(bytes: u64) -> Reset {
        AVAILABLE.with(|cell| cell.set(Some(Some(bytes))));
        MEASURED.with(|cell| cell.set(0));
        Reset
    }

    /// Report that the platform does not say what is available.
    pub(crate) fn unmeasured() -> Reset {
        AVAILABLE.with(|cell| cell.set(Some(None)));
        MEASURED.with(|cell| cell.set(0));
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

    /// A list asks for each of its millions of items.
    #[test]
    fn a_need_that_grows_by_small_amounts_is_measured_in_steps() {
        let _memory = test_memory::set(1024 * MIB);
        let mut measured = 0;
        let mut needed = 0;
        let refused = loop {
            needed += 4096;
            if let Err(error) = DecoderMemory::Available.check_growing(needed, &mut measured) {
                break error;
            }
        };
        assert!(matches!(refused, ArchiveError::MemoryNeeded { .. }));
        assert!(
            (1024 * MIB..=1040 * MIB + 4096).contains(&needed),
            "{needed}"
        );
        assert!(test_memory::measured() <= 50, "{}", test_memory::measured());
        // A bound that the user set or that work in the background has holds
        // to the byte.
        for memory in [DecoderMemory::Allowed(MIB), DecoderMemory::Background(MIB)] {
            let mut measured = 0;
            assert!(memory.check_growing(MIB, &mut measured).is_ok());
            assert!(memory.check_growing(MIB + 1, &mut measured).is_err());
        }
    }

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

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

    #[test]
    fn what_the_user_agreed_to_passes_for_that_work_only() {
        let _available = test_memory::set(270 * MIB);
        let agreed = DecoderMemory::Agreed(300 * MIB);
        assert_eq!(agreed.check(300 * MIB), Ok(()));
        assert_eq!(agreed.allowance(), 300 * MIB);
        assert_eq!(
            agreed.check(301 * MIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 301 * MIB,
                limit: MemoryLimit::Available { bytes: 270 * MIB },
            })
        );
        // Other work, which carries no agreement, asks again.
        assert!(DecoderMemory::Available.check(300 * MIB).is_err());
        // The user's own bound and background work do not change.
        assert!(DecoderMemory::Allowed(MIB).check(300 * MIB).is_err());
        assert!(DecoderMemory::Background(MIB).check(300 * MIB).is_err());
    }

    /// A need past what the format reads unasked is asked about even when
    /// the memory is there, until the user agrees to that much; the user's
    /// own bound allows it, and background work keeps its bound.
    #[test]
    fn a_need_past_what_is_read_unasked_waits_for_the_user() {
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
        // Agreeing to as much or more for the document lets it go on; less
        // does not.
        assert_eq!(
            DecoderMemory::Agreed(5 * GIB).check_asking_past(5 * GIB, 4 * GIB),
            Ok(())
        );
        assert_eq!(
            DecoderMemory::Agreed(5 * GIB - 1).check_asking_past(5 * GIB, 4 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 5 * GIB,
                limit: unasked,
            })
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

    /// A platform that does not say what is available takes no more than
    /// it would unasked: a larger need is refused, named as unmeasured, so
    /// the desktop asks and the command line needs the option.
    #[test]
    fn memory_that_cannot_be_measured_is_not_taken_as_unlimited() {
        let _unmeasured = test_memory::unmeasured();
        assert_eq!(
            DecoderMemory::Available.check(BACKGROUND_DECODER_MEMORY),
            Ok(())
        );
        assert_eq!(
            DecoderMemory::Available.check(1024 * GIB),
            Err(ArchiveError::MemoryNeeded {
                needed: 1024 * GIB,
                limit: MemoryLimit::Unmeasured {
                    bytes: BACKGROUND_DECODER_MEMORY
                },
            })
        );
        assert_eq!(
            DecoderMemory::Available.allowance(),
            BACKGROUND_DECODER_MEMORY
        );
        assert_eq!(
            DecoderMemory::Available.refusal(BACKGROUND_DECODER_MEMORY + 1),
            MemoryLimit::Unmeasured {
                bytes: BACKGROUND_DECODER_MEMORY
            }
        );
        // What the user agreed to passes unmeasured.
        assert_eq!(DecoderMemory::Agreed(GIB).check(GIB), Ok(()));
        assert!(MemoryLimit::Unmeasured { bytes: 0 }.asks());
        assert!(MemoryLimit::Unasked { bytes: 0 }.asks());
        assert!(!MemoryLimit::Allowed { bytes: 0 }.asks());
    }

    /// A need and a bound that round to the same label are told apart by
    /// their bytes: a RAR 7 window of 4,308,598,784 bytes past 4 GiB.
    #[test]
    fn a_need_and_a_bound_that_read_the_same_name_their_bytes() {
        assert_eq!(
            memory_labels(5 * GIB, 4 * GIB),
            ("5 GiB".to_owned(), "4 GiB".to_owned())
        );
        assert_eq!(
            memory_labels(4_308_598_784, 4 * GIB),
            (
                "4 GiB (4,308,598,784 bytes)".to_owned(),
                "4 GiB (4,294,967,296 bytes)".to_owned()
            )
        );
        assert_eq!(
            memory_labels(64 * MIB, 64 * MIB - 1),
            (
                "64 MiB (67,108,864 bytes)".to_owned(),
                "64.0 MiB (67,108,863 bytes)".to_owned()
            )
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
