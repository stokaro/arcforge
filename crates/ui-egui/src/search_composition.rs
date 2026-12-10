//! Archive search while an input method composes (#41).
//!
//! egui keeps the uncommitted candidate in the field's text so it can draw
//! it. Filtering on it would reset the selection and start a listing job for
//! each keystroke of a reading that is not the query yet, and a Return that
//! confirms a candidate would also end the search. The archive is filtered
//! only by committed text, Return belongs to the input method while it
//! composes, and a canceled composition restores the query it replaced, as
//! inline rename does.

use egui::text::CCursorRange;
use egui::{Context, Event, Id, ImeEvent, Key, Modifiers};

/// The query and its selection from before a composition.
#[derive(Clone, Debug)]
struct Draft {
    text: String,
    cursor: Option<CCursorRange>,
}

#[derive(Debug, Default)]
pub(super) struct SearchComposition {
    draft: Option<Draft>,
    /// The field's text when it last drew. Another value means the query
    /// was replaced from elsewhere, and a draft no longer applies.
    shown: String,
}

/// What one frame of input meant for the search field.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Frame {
    /// The input method composed or committed this frame, so a Return in
    /// the same frame confirmed a candidate.
    ime: bool,
    committed: bool,
    canceled: bool,
}

impl SearchComposition {
    pub(super) fn composing(&self) -> bool {
        self.draft.is_some()
    }

    /// Read this frame's input method events before the field draws.
    pub(super) fn before_edit(&mut self, context: &Context, id: Id, query: &str) -> Frame {
        let mut frame = Frame::default();
        if query != self.shown {
            self.draft = None;
        }
        if !context.memory(|memory| memory.owns_ime_events(id)) {
            // Focus moved away; egui leaves the candidate in the text.
            frame.canceled = self.draft.is_some();
            return frame;
        }
        let mut composing = self.draft.is_some();
        // Copy the events out: reading the field's state inside the input
        // closure would lock the context twice.
        let events: Vec<ImeEvent> = context.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Ime(event) => Some(event.clone()),
                    _ => None,
                })
                .collect()
        });
        for event in events {
            match event {
                ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text) if text.is_empty() => {
                    if composing {
                        frame.ime = true;
                        frame.canceled = true;
                        composing = false;
                    }
                }
                ImeEvent::Preedit { text, .. } if !matches!(text.as_str(), "\r" | "\n") => {
                    frame.ime = true;
                    if !composing && self.draft.is_none() {
                        self.draft = Some(Draft {
                            text: query.to_owned(),
                            cursor: egui::TextEdit::load_state(context, id)
                                .and_then(|state| state.cursor.char_range()),
                        });
                    }
                    frame.canceled = false;
                    composing = true;
                }
                ImeEvent::Commit(text) if !matches!(text.as_str(), "\r" | "\n") => {
                    frame.ime = true;
                    frame.committed = true;
                    frame.canceled = false;
                    composing = false;
                }
                _ => {}
            }
        }
        if !composing && frame.committed {
            self.draft = None;
        }
        frame
    }

    /// After the field drew: restore a canceled composition's query and say
    /// whether the archive should be filtered by the field's text now.
    pub(super) fn after_edit(
        &mut self,
        context: &Context,
        id: Id,
        query: &mut String,
        frame: &Frame,
        changed: bool,
    ) -> bool {
        let filter = self.settle(context, id, query, frame, changed);
        self.shown.clone_from(query);
        filter
    }

    fn settle(
        &mut self,
        context: &Context,
        id: Id,
        query: &mut String,
        frame: &Frame,
        changed: bool,
    ) -> bool {
        if frame.canceled
            && let Some(draft) = self.draft.take()
        {
            // egui drops the candidate but not the selection it replaced.
            if *query != draft.text {
                query.clone_from(&draft.text);
                let mut state = egui::TextEdit::load_state(context, id).unwrap_or_default();
                state.cursor.set_char_range(draft.cursor);
                egui::TextEdit::store_state(context, id, state);
            }
            return false;
        }
        if self.draft.is_some() {
            if frame.committed {
                // A commit followed by a new candidate in one frame: the
                // committed part is the text without the candidate range.
                let committed = egui::TextEdit::load_state(context, id)
                    .and_then(|state| state.cursor.char_range())
                    .map(|range| without(query, range));
                if let (Some(committed), Some(draft)) = (committed, self.draft.as_mut()) {
                    let changed = committed != draft.text;
                    draft.text = committed;
                    draft.cursor = None;
                    return changed;
                }
            }
            return false;
        }
        changed || frame.committed
    }

    /// Whether a Return in this frame ends the search: not while it
    /// confirms a candidate.
    pub(super) fn consume_return(&self, context: &Context, frame: &Frame) -> bool {
        !frame.ime
            && !self.composing()
            && context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
    }

    /// The query to filter by: without an uncommitted candidate.
    pub(super) fn committed<'a>(&'a self, query: &'a str) -> &'a str {
        match &self.draft {
            Some(draft) if query == self.shown => &draft.text,
            _ => query,
        }
    }
}

/// `text` without the characters in `range`.
fn without(text: &str, range: CCursorRange) -> String {
    let [start, end] = range.sorted_cursors();
    let (start, end): (usize, usize) = (start.index.into(), end.index.into());
    text.chars()
        .enumerate()
        .filter(|(index, _)| *index < start || *index >= end)
        .map(|(_, character)| character)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::CCursor;

    /// A focused search field fed one frame of events at a time.
    struct Field {
        context: Context,
        id: Id,
        query: String,
        composition: SearchComposition,
        filtered: Vec<String>,
        focus_lost: bool,
    }

    impl Field {
        fn new(query: &str) -> Self {
            let mut field = Self {
                context: Context::default(),
                id: Id::unique("archive search under test"),
                query: query.to_owned(),
                composition: SearchComposition::default(),
                filtered: Vec::new(),
                focus_lost: false,
            };
            field
                .context
                .memory_mut(|memory| memory.request_focus(field.id));
            field.frame(Vec::new());
            field
        }

        fn frame(&mut self, events: Vec<Event>) {
            let Self {
                context,
                id,
                query,
                composition,
                filtered,
                focus_lost,
            } = self;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let frame = composition.before_edit(ui.ctx(), *id, query);
                    let response =
                        ui.add(egui::TextEdit::singleline(query).id(*id).return_key(None));
                    if composition.after_edit(ui.ctx(), *id, query, &frame, response.changed()) {
                        filtered.push(composition.committed(query).to_owned());
                    }
                    if composition.consume_return(ui.ctx(), &frame) {
                        ui.memory_mut(|memory| memory.surrender_focus(*id));
                        *focus_lost = true;
                    }
                },
            );
            output.textures_delta.clear();
        }

        fn select_all(&mut self) {
            let mut state = egui::TextEdit::load_state(&self.context, self.id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(self.query.chars().count()),
            )));
            egui::TextEdit::store_state(&self.context, self.id, state);
        }
    }

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    }

    fn commit(text: &str) -> Event {
        Event::Ime(ImeEvent::Commit(text.into()))
    }

    fn enter() -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn only_committed_text_filters_the_archive() {
        let mut field = Field::new("");
        field.frame(vec![preedit("に")]);
        field.frame(vec![preedit("にほ")]);
        field.frame(vec![preedit("日本")]);
        assert_eq!(field.query, "日本", "egui draws the candidate");
        assert!(field.filtered.is_empty(), "{:?}", field.filtered);
        // Return confirms the candidate and stays in the field.
        field.frame(vec![commit("日本"), enter()]);
        assert_eq!(field.query, "日本");
        assert_eq!(field.filtered, ["日本"]);
        assert!(!field.focus_lost);
        // A later Return ends the search as before.
        field.frame(vec![enter()]);
        assert!(field.focus_lost);
    }

    #[test]
    fn a_canceled_composition_restores_the_replaced_query() {
        let mut field = Field::new("guide");
        field.select_all();
        field.frame(vec![preedit("に")]);
        assert_eq!(field.query, "に");
        field.frame(vec![preedit("")]);
        assert_eq!(field.query, "guide");
        assert!(field.filtered.is_empty(), "{:?}", field.filtered);
        let state = egui::TextEdit::load_state(&field.context, field.id).unwrap();
        assert_eq!(
            state.cursor.char_range(),
            Some(CCursorRange::two(CCursor::new(0), CCursor::new(5)))
        );
        // Plain typing still filters at once.
        field.frame(vec![Event::Text("s".into())]);
        assert_eq!(field.filtered.len(), 1);
    }

    #[test]
    fn a_commit_followed_by_a_new_candidate_filters_by_the_committed_part() {
        let mut field = Field::new("");
        field.frame(vec![preedit("にほん")]);
        field.frame(vec![commit("日本"), preedit("ご")]);
        assert_eq!(field.query, "日本ご");
        assert_eq!(field.filtered, ["日本"]);
        field.frame(vec![commit("語")]);
        assert_eq!(field.filtered, ["日本", "日本語"]);
    }

    #[test]
    fn losing_focus_mid_composition_keeps_the_committed_query() {
        let mut field = Field::new("a");
        field.frame(vec![preedit("に")]);
        assert_eq!(field.query, "aに");
        field
            .context
            .memory_mut(|memory| memory.surrender_focus(field.id));
        field.frame(Vec::new());
        assert_eq!(field.query, "a");
        assert!(field.filtered.is_empty(), "{:?}", field.filtered);
    }

    #[test]
    fn a_query_replaced_elsewhere_mid_composition_is_kept() {
        let mut field = Field::new("a");
        field.frame(vec![preedit("に")]);
        assert_eq!(field.composition.committed(&field.query), "a");
        // Closing the archive clears the query and its filter at once.
        field.query.clear();
        assert_eq!(field.composition.committed(&field.query), "");
        field
            .context
            .memory_mut(|memory| memory.surrender_focus(field.id));
        field.frame(Vec::new());
        assert_eq!(field.query, "");
        assert!(!field.composition.composing());
    }
}
