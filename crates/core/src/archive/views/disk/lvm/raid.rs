//! Where the pieces of a RAID volume are. The names and layouts are the ones of
//! `lvmraid(7)`.

/// Which image has a piece of the data, and which piece of the image it is.
pub(super) type Place = (usize, u64);

/// How the pieces go round over the images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// All images have data.
    Stripes,
    /// Each piece is there this many times, on neighbors.
    Copies(usize),
    /// Parity moves from image to image, or stays on the last ones.
    Parity {
        round: Round,
        /// How many images at the end have only parity.
        fixed: usize,
    },
    /// Two parities that move together.
    Double(Pair),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Round {
    /// It stays on the first image.
    First,
    Fixed,
    LeftAsymmetric,
    RightAsymmetric,
    LeftSymmetric,
    RightSymmetric,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pair {
    ZeroRestart,
    NextRestart,
    NextContinue,
}

impl Layout {
    /// The layout of a segment of this type.
    pub fn of(kind: &str, copies: u64) -> Option<Self> {
        use Round::{Fixed, LeftAsymmetric, LeftSymmetric, RightAsymmetric, RightSymmetric};
        let parity = |round, fixed| Some(Self::Parity { round, fixed });
        match kind {
            "raid0" | "raid0_meta" => Some(Self::Stripes),
            "raid10" | "raid10_near" => Some(Self::Copies(usize::try_from(copies.max(1)).ok()?)),
            "raid4" => parity(Round::First, 0),
            "raid5_n" => parity(Fixed, 1),
            "raid5" | "raid5_ls" => parity(LeftSymmetric, 0),
            "raid5_la" => parity(LeftAsymmetric, 0),
            "raid5_ra" => parity(RightAsymmetric, 0),
            "raid5_rs" => parity(RightSymmetric, 0),
            "raid6_n_6" => parity(Fixed, 2),
            "raid6_ls_6" => parity(LeftSymmetric, 1),
            "raid6_la_6" => parity(LeftAsymmetric, 1),
            "raid6_ra_6" => parity(RightAsymmetric, 1),
            "raid6_rs_6" => parity(RightSymmetric, 1),
            "raid6" | "raid6_zr" => Some(Self::Double(Pair::ZeroRestart)),
            "raid6_nr" => Some(Self::Double(Pair::NextRestart)),
            "raid6_nc" => Some(Self::Double(Pair::NextContinue)),
            _ => None,
        }
    }

    /// How many of `images` have data in each row.
    pub fn data(self, images: usize) -> Option<usize> {
        let data = match self {
            Self::Stripes => images,
            // Copies can go on in the next row.
            Self::Copies(copies) => images.checked_div(copies)?,
            Self::Parity {
                round: Round::Fixed,
                fixed,
            } => images.checked_sub(fixed)?,
            Self::Parity { fixed, .. } => images.checked_sub(fixed + 1)?,
            Self::Double(_) => images.checked_sub(2)?,
        };
        (data > 0).then_some(data)
    }

    /// The places that have piece `number`, with `images` images.
    pub fn places(self, number: u64, images: usize) -> impl Iterator<Item = Place> {
        let (copies, first) = match self {
            Self::Copies(copies) => (copies, None),
            _ => (1, Some(self.place(number, images))),
        };
        (0..copies as u64).map(move |copy| {
            first.unwrap_or_else(|| {
                let at = number * copies as u64 + copy;
                ((at % images as u64) as usize, at / images as u64)
            })
        })
    }

    fn place(self, number: u64, images: usize) -> Place {
        let data = self.data(images).unwrap_or(1);
        let (row, piece) = (number / data as u64, (number % data as u64) as usize);
        let image = match self {
            Self::Stripes | Self::Copies(_) => piece,
            Self::Parity { round, fixed } => {
                let images = images - fixed;
                let turn = (row % images as u64) as usize;
                let last = images - 1;
                match round {
                    Round::First => piece + 1,
                    Round::Fixed => piece,
                    Round::LeftAsymmetric => piece + usize::from(piece >= last - turn),
                    Round::RightAsymmetric => piece + usize::from(piece >= turn),
                    Round::LeftSymmetric => (last - turn + 1 + piece) % images,
                    Round::RightSymmetric => (turn + 1 + piece) % images,
                }
            }
            Self::Double(pair) => {
                let last = images - 1;
                let turn = |row: u64| (row % images as u64) as usize;
                let restart = |parity: usize| match parity {
                    parity if parity == last => piece + 1,
                    parity => piece + 2 * usize::from(piece >= parity),
                };
                match pair {
                    Pair::ZeroRestart => restart(turn(row)),
                    Pair::NextRestart => restart(last - turn(row + 1)),
                    Pair::NextContinue => (last - turn(row) + 1 + piece) % images,
                }
            }
        };
        (image, row)
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;

    /// The rows of the document of `md`, with the pieces by their numbers.
    #[test]
    fn pieces_go_round_as_the_layouts_say() {
        for (kind, images, wanted) in [
            ("raid0", 2, ["01", "23", "45"]),
            ("raid4", 3, ["-01", "-23", "-45"]),
            ("raid5_n", 3, ["01-", "23-", "45-"]),
            ("raid5_ls", 3, ["01-", "3-2", "-45"]),
            ("raid5_la", 3, ["01-", "2-3", "-45"]),
            ("raid5_rs", 3, ["-01", "3-2", "45-"]),
            ("raid5_ra", 3, ["-01", "2-3", "45-"]),
            ("raid6_zr", 5, ["--012", "3--45", "67--8"]),
            ("raid6_nr", 5, ["012--", "34--5", "6--78"]),
            ("raid6_nc", 5, ["012--", "45--3", "8--67"]),
            ("raid6_ls_6", 4, ["01--", "3-2-", "-45-"]),
        ] {
            let layout = Layout::of(kind, 0).unwrap();
            let mut rows = vec![vec!['-'; images]; 3];
            for number in 0..layout.data(images).unwrap() as u64 * 3 {
                let (image, row) = layout.places(number, images).next().unwrap();
                rows[row as usize][image] = char::from_digit(number as u32, 10).unwrap();
            }
            let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
            assert_eq!(rows, wanted, "{kind}");
        }
        let copies = Layout::of("raid10", 2).unwrap();
        let places: Vec<_> = copies.places(3, 4).collect();
        assert_eq!(places, [(2, 1), (3, 1)]);
    }
}
