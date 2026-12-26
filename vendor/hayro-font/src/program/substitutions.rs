//! ArcForge: how much work the auto-hinter has with the substitutions of a font.
//!
//! The auto-hinter of skrifa reads the table `GSUB` for each of about 90 styles, and nothing can stop
//! it. The table has numbers of 16 bits inside of each other, and a wrong font can use one part of
//! it for many of them. So a file of 90 KB with a few wrong bytes has kept it busy for minutes. A
//! good font has less than a step for each byte.

use skrifa::raw::tables::gsub::{
    AlternateSubst, Gsub, LigatureSubst, MultipleSubst, ReverseChainSingleSubst, SingleSubst,
    SubstitutionSubtables,
};
use skrifa::raw::tables::layout::{ChainedSequenceContext, SequenceContext};

/// The steps that a font may need. Of 1,936 fonts for all kinds of scripts, the highest needs 50,231.
const MOST: usize = 1 << 20;

/// Whether the auto-hinter is done with these substitutions in a short time.
pub(super) fn are_small(table: &Gsub<'_>) -> bool {
    Steps(MOST).count(table).is_some()
}

struct Steps(usize);

impl Steps {
    fn take(&mut self, count: usize) -> Option<()> {
        self.0 = self.0.checked_sub(count)?;
        Some(())
    }

    /// Goes through the table once, as the auto-hinter does it. `None` is too much.
    fn count(&mut self, gsub: &Gsub<'_>) -> Option<()> {
        let (Ok(scripts), Ok(features), Ok(lookups)) =
            (gsub.script_list(), gsub.feature_list(), gsub.lookup_list())
        else {
            return Some(());
        };

        // Variable fonts have other lookups for some of their instances.
        let mut variations = 0;
        if let Some(Ok(table)) = gsub.feature_variations() {
            for record in table.feature_variation_records() {
                let substitution = record.feature_table_substitution(table.offset_data());
                let count =
                    substitution.map_or(0, |table| table.map_or(0, |t| t.substitutions().len()));
                self.take(1 + count)?;
                variations += 1 + count;
            }
        }

        for record in scripts.script_records() {
            self.take(1)?;
            let Ok(script) = record.script(scripts.offset_data()) else {
                continue;
            };
            let languages = script.lang_sys_records().iter();
            let languages = languages.map(|record| record.lang_sys(script.offset_data()));
            for language in languages.chain(script.default_lang_sys()) {
                self.take(1)?;
                let Ok(language) = language else {
                    continue;
                };
                for index in language.feature_indices() {
                    self.take(1 + variations)?;
                    if let Ok(feature) = features.get(index.get()) {
                        self.take(feature.element.lookup_list_indices().len())?;
                    }
                }
            }
        }

        for lookup in lookups.lookups().iter() {
            self.take(1)?;
            if let Ok(tables) = lookup.and_then(|lookup| lookup.subtables()) {
                self.count_lookup(&tables)?;
            }
        }
        Some(())
    }

    fn count_lookup(&mut self, tables: &SubstitutionSubtables<'_>) -> Option<()> {
        /// The entries of each set in a table. A part of the formats has places that can be empty.
        macro_rules! sets {
            ($table:expr, $sets:ident, $entries:ident) => {
                for set in $table.$sets().iter() {
                    self.take(1)?;
                    if let Ok(set) = set {
                        self.take(set.$entries().len())?;
                    }
                }
            };
        }
        /// The same with rules, which have entries of their own.
        macro_rules! rules {
            ($table:expr, $sets:ident, $rules:ident) => {
                for set in $table.$sets().iter() {
                    self.take(1)?;
                    if let Some(Ok(set)) = set {
                        for rule in set.$rules().iter() {
                            self.take(1)?;
                            if let Ok(rule) = rule {
                                self.take(rule.seq_lookup_records().len())?;
                            }
                        }
                    }
                }
            };
        }
        macro_rules! coverage {
            ($table:expr) => {
                if let Ok(coverage) = $table.coverage() {
                    for _ in coverage.iter() {
                        self.take(1)?;
                    }
                }
            };
        }
        macro_rules! tables {
            ($tables:expr, $table:ident, $body:expr) => {
                for $table in $tables.iter() {
                    self.take(1)?;
                    if let Ok($table) = $table {
                        $body
                    }
                }
            };
        }

        match tables {
            SubstitutionSubtables::Single(tables) => tables!(
                tables,
                table,
                match table {
                    SingleSubst::Format1(table) => coverage!(table),
                    SingleSubst::Format3(table) => coverage!(table),
                    SingleSubst::Format2(table) => self.take(table.substitute_glyph_ids().len())?,
                    SingleSubst::Format4(table) => self.take(table.substitute_glyph_ids().len())?,
                }
            ),
            SubstitutionSubtables::Multiple(tables) => tables!(
                tables,
                table,
                match table {
                    MultipleSubst::Format1(table) => sets!(table, sequences, substitute_glyph_ids),
                    MultipleSubst::Format2(table) => sets!(table, sequences, substitute_glyph_ids),
                }
            ),
            SubstitutionSubtables::Alternate(tables) => tables!(
                tables,
                table,
                match table {
                    AlternateSubst::Format1(table) =>
                        sets!(table, alternate_sets, alternate_glyph_ids),
                    AlternateSubst::Format2(table) =>
                        sets!(table, alternate_sets, alternate_glyph_ids),
                }
            ),
            SubstitutionSubtables::Ligature(tables) => tables!(
                tables,
                table,
                match table {
                    LigatureSubst::Format1(table) => sets!(table, ligature_sets, ligatures),
                    LigatureSubst::Format2(table) => sets!(table, ligature_sets, ligatures),
                }
            ),
            SubstitutionSubtables::Contextual(tables) => tables!(
                tables,
                table,
                match table {
                    SequenceContext::Format1(table) => rules!(table, seq_rule_sets, seq_rules),
                    SequenceContext::Format4(table) => rules!(table, seq_rule_sets, seq_rules),
                    SequenceContext::Format2(table) => {
                        rules!(table, class_seq_rule_sets, class_seq_rules);
                    }
                    SequenceContext::Format5(table) => {
                        rules!(table, class_seq_rule_sets, class_seq_rules);
                    }
                    SequenceContext::Format3(table) =>
                        self.take(table.seq_lookup_records().len())?,
                    SequenceContext::Format6(table) =>
                        self.take(table.seq_lookup_records().len())?,
                }
            ),
            SubstitutionSubtables::ChainContextual(tables) => tables!(
                tables,
                table,
                match table {
                    ChainedSequenceContext::Format1(table) => {
                        rules!(table, chained_seq_rule_sets, chained_seq_rules);
                    }
                    ChainedSequenceContext::Format4(table) => {
                        rules!(table, chained_seq_rule_sets, chained_seq_rules);
                    }
                    ChainedSequenceContext::Format2(table) => {
                        rules!(table, chained_class_seq_rule_sets, chained_class_seq_rules);
                    }
                    ChainedSequenceContext::Format5(table) => {
                        rules!(table, chained_class_seq_rule_sets, chained_class_seq_rules);
                    }
                    ChainedSequenceContext::Format3(table) => {
                        self.take(table.seq_lookup_records().len())?;
                    }
                }
            ),
            SubstitutionSubtables::Reverse(tables) => tables!(
                tables,
                table,
                match table {
                    ReverseChainSingleSubst::Format1(table) => {
                        self.take(table.substitute_glyph_ids().len())?;
                    }
                    ReverseChainSingleSubst::Format2(table) => {
                        self.take(table.substitute_glyph_ids().len())?;
                    }
                }
            ),
            SubstitutionSubtables::EmptyExtension => {}
        }
        Some(())
    }
}
