//! Archive search while an input method composes (#41).
//!
//! egui keeps the uncommitted candidate in the field's text so it can draw
//! it. Filtering on it would reset the selection and start a listing job for
//! each keystroke of a reading that is not the query yet, and a Return that
//! confirms a candidate would also end the search. The archive is filtered
//! only by committed text, Return belongs to the input method while it
//! composes, and a canceled composition restores the query it replaced, as
//! inline rename does.

use egui::text::{CCursor, CCursorRange};
use egui::{Context, Event, Id, ImeEvent, Key, Modifiers};

use super::keys;

/// The committed query and its selection, without a candidate.
#[derive(Clone, Debug)]
struct Draft {
    text: String,
    cursor: Option<CCursorRange>,
}

impl Draft {
    /// Type `inserted` as the field does: over the selection, or at the end
    /// of a field that has no cursor yet.
    fn insert(&mut self, inserted: &str) {
        let length = self.text.chars().count();
        let (start, end) = self.cursor.map_or((length, length), |range| {
            let [start, end] = range.sorted_cursors();
            (start.index.into(), end.index.into())
        });
        let mut text: String = self.text.chars().take(start).collect();
        text.push_str(inserted);
        let cursor = text.chars().count();
        text.extend(self.text.chars().skip(end));
        self.text = text;
        self.cursor = Some(CCursorRange::one(CCursor::new(cursor)));
    }
}

#[derive(Debug, Default)]
pub(super) struct SearchComposition {
    /// The query a composition in progress leaves when it is canceled.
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
    /// Text was typed, pasted or committed.
    typed: bool,
    /// A composition was canceled and nothing was typed after it.
    canceled: bool,
}

impl SearchComposition {
    pub(super) fn composing(&self) -> bool {
        self.draft.is_some()
    }

    /// Follow this frame's text and input method events, in their order,
    /// before the field draws. One frame can bring a cancel and the next
    /// typed character, or a character and the candidate after it. Keys
    /// such as Backspace in such a frame are not followed.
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
        // Copy the events out: reading the field's state inside the input
        // closure would lock the context twice.
        let events: Vec<Event> = context.input(|input| {
            input
                .events
                .iter()
                .filter(|event| matches!(event, Event::Ime(_) | Event::Text(_) | Event::Paste(_)))
                .cloned()
                .collect()
        });
        if events.is_empty() {
            return frame;
        }
        let mut composing = self.draft.is_some();
        let mut committed = self.draft.take().unwrap_or_else(|| Draft {
            text: query.to_owned(),
            cursor: egui::TextEdit::load_state(context, id)
                .and_then(|state| state.cursor.char_range()),
        });
        // egui ignores a lone line end in typed and composed text.
        let line_end = |text: &str| matches!(text, "\r" | "\n");
        for event in events {
            let inserted = match event {
                Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text))
                    if text.is_empty() =>
                {
                    if composing {
                        frame.ime = true;
                        frame.canceled = true;
                        composing = false;
                    }
                    continue;
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) if !line_end(&text) => {
                    frame.ime = true;
                    frame.canceled = false;
                    composing = true;
                    continue;
                }
                Event::Ime(ImeEvent::Commit(text)) if !line_end(&text) => {
                    frame.ime = true;
                    text
                }
                Event::Text(text) if !text.is_empty() && !line_end(&text) => text,
                Event::Paste(text) if !text.is_empty() => text.replace(['\r', '\n'], " "),
                _ => continue,
            };
            // The field puts it in place of the candidate.
            committed.insert(&inserted);
            frame.typed = true;
            frame.canceled = false;
            composing = false;
        }
        if composing || frame.canceled {
            self.draft = Some(committed);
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
            // egui drops the candidate but does not bring back the selection
            // it replaced.
            if *query != draft.text {
                query.clone_from(&draft.text);
                let mut state = egui::TextEdit::load_state(context, id).unwrap_or_default();
                state.cursor.set_char_range(draft.cursor);
                egui::TextEdit::store_state(context, id, state);
            }
            return frame.typed;
        }
        if self.composing() {
            return frame.typed;
        }
        changed || frame.typed
    }

    /// Whether a Return in this frame ends the search: not while it
    /// confirms a candidate.
    pub(super) fn consume_return(&self, context: &Context, frame: &Frame) -> bool {
        !frame.ime
            && !self.composing()
            && context.input_mut(|input| keys::consume(input, Modifiers::NONE, Key::Enter))
    }

    /// The query to filter by: without an uncommitted candidate.
    pub(super) fn committed<'a>(&'a self, query: &'a str) -> &'a str {
        match &self.draft {
            Some(draft) if query == self.shown => &draft.text,
            _ => query,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn text_typed_in_the_frame_of_a_cancel_is_kept() {
        let mut field = Field::new("a");
        field.frame(vec![preedit("に")]);
        field.frame(vec![preedit(""), Event::Text("s".into())]);
        assert_eq!(field.query, "as");
        assert_eq!(field.filtered, ["as"]);
        field.frame(vec![Event::Text("t".into())]);
        assert_eq!(field.query, "ast", "typing goes on after the new text");
    }

    #[test]
    fn text_typed_before_a_candidate_in_one_frame_outlives_its_cancel() {
        let mut field = Field::new("a");
        field.frame(vec![Event::Text("s".into()), preedit("に")]);
        assert_eq!(field.query, "asに");
        assert_eq!(field.filtered, ["as"]);
        field.frame(vec![preedit("")]);
        assert_eq!(field.query, "as");
        field.frame(vec![Event::Text("t".into())]);
        assert_eq!(field.query, "ast");
        assert_eq!(field.filtered, ["as", "ast"]);
    }

    #[test]
    fn text_typed_over_a_selection_restored_by_a_cancel_replaces_it() {
        let mut field = Field::new("guide");
        field.select_all();
        field.frame(vec![preedit("に")]);
        field.frame(vec![preedit(""), Event::Text("s".into())]);
        assert_eq!(field.query, "s", "the cancel gave the selection back first");
        assert_eq!(field.filtered, ["s"]);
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
