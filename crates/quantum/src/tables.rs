//! The slot tables of matches: each slot is a base value and a count of
//! extra bits read after the slot's symbol.

/// The position slots: offsets up to 2 MiB, the largest window.
pub(crate) const POSITION_SLOTS: usize = 42;
/// The length slots of the long-match selector.
pub(crate) const LENGTH_SLOTS: usize = 27;

/// A slot's base and the number of extra bits added to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Slot {
    pub(crate) base: u32,
    pub(crate) extra: u8,
}

/// Slots 0 to 3 are the offsets 0 to 3; from slot 4 on, each pair of slots
/// takes one more extra bit, and the bases are 2·2^n and 3·2^n.
pub(crate) const POSITION: [Slot; POSITION_SLOTS] = {
    let mut slots = [Slot { base: 0, extra: 0 }; POSITION_SLOTS];
    let mut slot = 0;
    while slot < POSITION_SLOTS {
        slots[slot] = if slot < 4 {
            Slot {
                base: slot as u32,
                extra: 0,
            }
        } else {
            let extra = (slot / 2 - 1) as u8;
            Slot {
                base: (2 | (slot as u32 & 1)) << extra,
                extra,
            }
        };
        slot += 1;
    }
    slots
};

/// Slots 0 to 5 are the lengths 0 to 5 (before the 5 added to every long
/// match); slots 6 to 25 come in fours with one more extra bit for each
/// four, each base following the range of the slot before it; slot 26 is
/// 254 alone.
pub(crate) const LENGTH: [Slot; LENGTH_SLOTS] = {
    let mut slots = [Slot { base: 0, extra: 0 }; LENGTH_SLOTS];
    let mut slot = 0;
    while slot < LENGTH_SLOTS {
        slots[slot] = if slot < 6 {
            Slot {
                base: slot as u32,
                extra: 0,
            }
        } else if slot < LENGTH_SLOTS - 1 {
            let before = slots[slot - 1];
            Slot {
                base: before.base + (1 << before.extra),
                extra: ((slot - 2) / 4) as u8,
            }
        } else {
            let before = slots[slot - 1];
            Slot {
                base: before.base + (1 << before.extra),
                extra: 0,
            }
        };
        slot += 1;
    }
    slots
};

/// The number of position slots a window of 2^`bits` bytes uses: just
/// enough to reach every byte in it.
pub(crate) const fn position_slots(bits: u8) -> usize {
    20 + 2 * (bits as usize - 10)
}

/// The most position slots a match of 3 and a match of 4 bytes use,
/// whatever the window.
pub(crate) const SHORT3_SLOTS: usize = 24;
pub(crate) const SHORT4_SLOTS: usize = 36;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_slots_reach_every_offset_of_their_window() {
        assert_eq!(POSITION[4], Slot { base: 4, extra: 1 });
        assert_eq!(POSITION[13], Slot { base: 96, extra: 5 });
        assert_eq!(
            POSITION[41],
            Slot {
                base: 1_572_864,
                extra: 19
            }
        );
        for pair in POSITION.windows(2) {
            assert_eq!(pair[0].base + (1 << pair[0].extra), pair[1].base);
        }
        for bits in 10..=21_u8 {
            let last = POSITION[position_slots(bits) - 1];
            // An offset is the slot's value plus one.
            assert_eq!(last.base + (1 << last.extra), 1 << bits, "window 2^{bits}");
        }
    }

    #[test]
    fn length_slots_cover_every_long_match_once() {
        assert_eq!(LENGTH[6], Slot { base: 6, extra: 1 });
        assert_eq!(LENGTH[10], Slot { base: 14, extra: 2 });
        assert_eq!(
            LENGTH[22],
            Slot {
                base: 126,
                extra: 5
            }
        );
        assert_eq!(
            LENGTH[25],
            Slot {
                base: 222,
                extra: 5
            }
        );
        assert_eq!(
            LENGTH[26],
            Slot {
                base: 254,
                extra: 0
            }
        );
        for pair in LENGTH.windows(2) {
            assert_eq!(pair[0].base + (1 << pair[0].extra), pair[1].base);
        }
    }
}
