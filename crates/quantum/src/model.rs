//! The adaptive models the arithmetic decoder reads symbols with.
//!
//! A model is a table of symbols, each with a cumulative frequency: the
//! sum of the frequencies of the entries from it to the end of the table.
//! One more entry after the last holds 0, so the first entry's value is
//! the model's total. Every model starts with its symbols in order, each
//! with frequency 1, and updates the same way.

/// The most entries a model has: a literal model's 64.
pub(crate) const MAX_ENTRIES: usize = 64;
/// What a decoded symbol adds to its frequency.
const STEP: u16 = 8;
/// The total above which a model halves its frequencies.
const LIMIT: u16 = 3800;
/// How many halvings pass before the first reordering, and between later
/// ones.
const FIRST_REORDER: u8 = 4;
const REORDER: u8 = 50;

#[derive(Clone, Debug)]
pub(crate) struct Model {
    entries: usize,
    first: u16,
    symbols: [u16; MAX_ENTRIES],
    /// `entries + 1` values, the last 0.
    cumulative: [u16; MAX_ENTRIES + 1],
    halvings_to_reorder: u8,
}

impl Model {
    /// A model of `entries` symbols from `first` on.
    pub(crate) fn new(first: u16, entries: usize) -> Self {
        debug_assert!((1..=MAX_ENTRIES).contains(&entries));
        let mut model = Self {
            entries,
            first,
            symbols: [0; MAX_ENTRIES],
            cumulative: [0; MAX_ENTRIES + 1],
            halvings_to_reorder: FIRST_REORDER,
        };
        model.reset();
        model
    }

    pub(crate) fn reset(&mut self) {
        for index in 0..self.entries {
            self.symbols[index] = self.first + index as u16;
            self.cumulative[index] = (self.entries - index) as u16;
        }
        self.cumulative[self.entries] = 0;
        self.halvings_to_reorder = FIRST_REORDER;
    }

    pub(crate) fn total(&self) -> u16 {
        self.cumulative[0]
    }

    /// The cumulative frequency of entry `index`; `entries` gives 0.
    pub(crate) fn cumulative(&self, index: usize) -> u16 {
        self.cumulative[index]
    }

    pub(crate) fn symbol(&self, index: usize) -> u16 {
        self.symbols[index]
    }

    /// The entry whose range holds `value`: the last entry whose cumulative
    /// frequency is above it.
    pub(crate) fn find(&self, value: u32) -> usize {
        let mut index = 1;
        while index < self.entries && u32::from(self.cumulative[index]) > value {
            index += 1;
        }
        index - 1
    }

    /// Count entry `index` as read.
    pub(crate) fn update(&mut self, index: usize) {
        for value in &mut self.cumulative[..=index] {
            *value += STEP;
        }
        if self.cumulative[0] > LIMIT {
            self.halve();
        }
    }

    fn halve(&mut self) {
        self.halvings_to_reorder -= 1;
        if self.halvings_to_reorder > 0 {
            // Halve the cumulative frequencies from the end, keeping every
            // entry's frequency at least 1.
            for index in (0..self.entries).rev() {
                let halved = self.cumulative[index] / 2;
                let after = self.cumulative[index + 1];
                self.cumulative[index] = if halved <= after { after + 1 } else { halved };
            }
            return;
        }
        self.halvings_to_reorder = REORDER;
        let mut frequencies = [0_u16; MAX_ENTRIES];
        for (index, frequency) in frequencies[..self.entries].iter_mut().enumerate() {
            let own = self.cumulative[index] - self.cumulative[index + 1];
            *frequency = own.div_ceil(2);
        }
        // Most frequent first. The order of equal frequencies is part of the
        // format: each entry is compared with every one after it and swapped
        // with any that is more frequent.
        for index in 0..self.entries {
            for later in index + 1..self.entries {
                if frequencies[index] < frequencies[later] {
                    frequencies.swap(index, later);
                    self.symbols.swap(index, later);
                }
            }
        }
        for index in (0..self.entries).rev() {
            self.cumulative[index] = self.cumulative[index + 1] + frequencies[index];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_model_counts_each_symbol_once() {
        let model = Model::new(64, 4);
        assert_eq!(model.total(), 4);
        assert_eq!(
            (0..4).map(|index| model.symbol(index)).collect::<Vec<_>>(),
            [64, 65, 66, 67]
        );
        assert_eq!(model.cumulative(4), 0);
        // Values 3 down to 0 fall in entries 0 to 3.
        assert_eq!(
            (0..4).map(|value| model.find(value)).collect::<Vec<_>>(),
            [3, 2, 1, 0]
        );
    }

    #[test]
    fn reading_a_symbol_raises_its_frequency_by_eight() {
        let mut model = Model::new(0, 3);
        model.update(1);
        assert_eq!(
            (0..=3)
                .map(|index| model.cumulative(index))
                .collect::<Vec<_>>(),
            [11, 10, 1, 0]
        );
    }

    #[test]
    fn halving_keeps_every_frequency_above_zero() {
        let mut model = Model::new(0, 7);
        // Only entry 0 is read until the total passes the limit.
        let mut reads = 0;
        while model.halvings_to_reorder == FIRST_REORDER {
            model.update(0);
            reads += 1;
        }
        assert_eq!(reads, (3800 - 7) / 8 + 1);
        let frequencies: Vec<u16> = (0..7)
            .map(|index| model.cumulative(index) - model.cumulative(index + 1))
            .collect();
        assert!(frequencies.iter().all(|&frequency| frequency >= 1));
        assert!(model.total() <= 3800 / 2 + 7);
    }

    #[test]
    fn reordering_puts_the_most_frequent_symbol_first() {
        let mut model = Model::new(0, 7);
        while model.halvings_to_reorder != REORDER {
            model.update(6);
        }
        assert_eq!(model.symbol(0), 6);
        let frequencies: Vec<u16> = (0..7)
            .map(|index| model.cumulative(index) - model.cumulative(index + 1))
            .collect();
        assert!(frequencies.windows(2).all(|pair| pair[0] >= pair[1]));
    }
}
