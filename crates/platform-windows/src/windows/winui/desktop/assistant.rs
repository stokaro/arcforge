//! An owned archive operation window on the same dispatcher as the document.
//! The workspace decides which rows apply and whether Create is possible.

use super::super::{Local, bindings::*, string};
use super::{Action, Input, Owner, Progress, file_drop, part, questions::Questions, settings};
use arcforge_form::{Form, FormEvent};
use std::num::NonZeroIsize;
use std::rc::Rc;
use std::sync::Arc;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWLP_HWNDPARENT, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos,
};
use xaml_collections::IVector;
use xaml_core::{EventRevoker, IInspectable, Interface, Result};

pub(super) struct Panel {
    pub(super) owner: Owner,
    pub(super) questions: Rc<Questions>,
    parent: NonZeroIsize,
    disabled: bool,
    pub(super) window: Window,
    shell: IFrameworkElement,
    input: Rc<Input>,
    events: Vec<EventRevoker>,
    rows: Vec<EventRevoker>,
    pending_focus: Option<(u16, UIElement)>,
    initial_name: Rc<std::cell::Cell<bool>>,
    confirming_focus: bool,
    pending_selection: Option<(i32, i32)>,
    compact: bool,
    progress: Option<Progress>,
}

impl Panel {
    pub(super) fn open(parent: &Owner, caption: crate::MenuAppearance) -> Result<Self> {
        let shell = XamlReader::Load(include_str!("assistant.xaml"))
            .inspect_err(|error| eprintln!("arcforge: assistant XAML: {error}"))?
            .cast::<IFrameworkElement>()?;
        let window = Window::new()?;
        let initialize = || -> Result<_> {
            window.SetContent(&shell.cast::<UIElement>()?)?;
            let frame = window.cast::<IWindow2>()?.AppWindow()?;
            let owner = Owner(
                NonZeroIsize::new(frame.Id()?.value as isize)
                    .ok_or_else(xaml_core::Error::from_thread)?,
            );
            // SAFETY: Both HWNDs are live top-level windows owned by this
            // dispatcher. GWLP_HWNDPARENT sets ownership without reparenting.
            unsafe {
                SetWindowLongPtrW(owner.0.get() as _, GWLP_HWNDPARENT, parent.0.get());
            }
            if let Some(area) = crate::window_space(parent.0.get()) {
                // SAFETY: Both HWNDs are live on this dispatcher. Position
                // the new window once, before activation or a user resize.
                unsafe {
                    let dpi = GetDpiForWindow(parent.0.get() as _);
                    let [x, y, width, height] =
                        crate::assistant_bounds(area.visible, area.work, dpi);
                    SetWindowPos(
                        owner.0.get() as _,
                        std::ptr::null_mut(),
                        x,
                        y,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                }
            }
            super::follow_caption(&window, caption);
            let questions = Questions::new(owner.0.get(), shell.cast::<IUIElement>()?);
            Ok((owner, questions))
        };
        let (owner, questions) = initialize().inspect_err(|_| {
            let _ = window.Close();
        })?;
        let mut panel = Self {
            owner,
            questions,
            parent: parent.0,
            disabled: false,
            window,
            shell,
            input: Rc::default(),
            events: Vec::new(),
            rows: Vec::new(),
            pending_focus: None,
            initial_name: Rc::default(),
            confirming_focus: false,
            pending_selection: None,
            compact: false,
            progress: None,
        };
        panel
            .listen()
            .inspect_err(|error| eprintln!("arcforge: assistant controls: {error}"))?;
        file_drop::accept_shell_files(&panel.owner, &panel.input);
        Ok(panel)
    }

    fn listen(&mut self) -> Result<()> {
        let input = || Local::new(Rc::clone(&self.input));
        // Background enumeration can replace the initial name box.
        // Never reclaim focus once the user starts navigating the form.
        let root = self.shell.cast::<IUIElement>()?;
        let key = Local::new(Rc::clone(&self.initial_name));
        self.events.push(root.PreviewKeyDown(move |_, _| {
            if let Some(waiting) = key.get() {
                waiting.set(false);
            }
        })?);
        let pointer = Local::new(Rc::clone(&self.initial_name));
        self.events.push(root.PointerPressed(move |_, _| {
            if let Some(waiting) = pointer.get() {
                waiting.set(false);
            }
        })?);
        let close = input();
        self.events.push(self.window.Closed(move |_, args| {
            if let Some(input) = close.get() {
                if let Some(args) = args.as_ref() {
                    let _ = args.SetHandled(true);
                }
                input.send(Action::Assistant(FormEvent::Closed));
            }
        })?);
        file_drop::listen(&self.shell.cast()?, &self.input, &mut self.events)?;
        let at = input();
        self.events
            .push(part::<ISelector>(&self.shell, "Steps")?.SelectionChanged(
                move |sender, _| {
                    if let Some(input) = at.get()
                        && !input.syncing.get()
                        && let Some(index) = sender.as_ref().and_then(settings::selected)
                    {
                        input.form_event(FormEvent::Page(index));
                    }
                },
            )?);
        for name in ["Detail", "Back", "Forward", "Finish", "Cancel"] {
            let at = input();
            self.events
                .push(part::<IButtonBase>(&self.shell, name)?.Click(move |_, _| {
                    let Some(input) = at.get() else { return };
                    let form = input.assistant.borrow();
                    let Some(form) = form.as_ref() else { return };
                    let Some(assistant) = form.assistant.as_ref() else {
                        return;
                    };
                    let event = match name {
                        "Cancel" => Some(FormEvent::Closed),
                        _ if assistant.locked => None,
                        "Detail" => form
                            .detail_button()
                            .map(|(_, show)| FormEvent::Detail(show)),
                        "Back" => form.page.checked_sub(1).map(FormEvent::Page),
                        "Forward" => form.next_page().map(FormEvent::Page),
                        "Finish" if assistant.can_finish => Some(FormEvent::Finish),
                        _ => None,
                    };
                    if let Some(event) = event {
                        input.form_event(event);
                    }
                })?);
        }
        Ok(())
    }

    pub(super) fn poll(&self, actions: &mut Vec<Action>) {
        actions.extend(self.input.queue.take());
        let mut drops = Vec::new();
        if file_drop::poll(&self.input, &mut drops).is_err() {
            actions.push(Action::DropFailed);
        }
        for action in drops {
            actions.push(match action {
                Action::DropFiles(_, files) => Action::Assistant(FormEvent::Files(files)),
                other => other,
            });
        }
    }

    pub(super) fn update(
        &mut self,
        form: Arc<Form>,
        theme: ElementTheme,
        activate: bool,
        accept_files: bool,
        progress: Option<Progress>,
    ) -> Result<()> {
        self.input.accept_files.set(accept_files);
        if self.progress != progress {
            let meter: IUIElement = part(&self.shell, "Meter")?;
            meter.SetVisibility(visibility(progress.is_some()))?;
            if let Some(state) = progress {
                meter
                    .cast::<IProgressBar>()?
                    .SetIsIndeterminate(state.fraction.is_none())?;
                if let Some(value) = state.fraction {
                    meter.cast::<IRangeBase>()?.SetValue(f64::from(value))?;
                }
            }
            part::<IControl>(&self.shell, "Cancel")?
                .SetIsEnabled(progress.is_none_or(|state| state.can_cancel))?;
            self.progress = progress;
        }
        if self.shell.RequestedTheme()? != theme {
            self.shell.SetRequestedTheme(theme)?;
        }
        let compact = (1.0..645.0).contains(&self.shell.ActualWidth()?);
        let before = self.input.assistant.borrow().clone();
        let changed =
            compact != self.compact || before.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &form));
        if changed {
            self.input.syncing.set(true);
            self.input.assistant.replace(Some(Arc::clone(&form)));
            let result = self.render(&form, before.as_deref(), compact);
            self.input.syncing.set(false);
            result?;
        }
        if before.is_none() || activate {
            // Activate a complete form. With just the XAML skeleton WinUI
            // can assign the first keyboard focus to the footer instead.
            self.window.Activate()?;
        }
        if before.is_none() {
            // SAFETY: Both windows belong to the same document. Activate
            // the child first and only reenable the owner if we disabled it.
            self.disabled = unsafe { EnableWindow(self.parent.get() as _, 0) == 0 };
        }
        self.finish_focus()
    }

    /// The new controls do not have a layout on the first timer tick.
    /// Keep a single request until WinUI accepts it, then leave the user's
    /// subsequent Tab or mouse navigation alone.
    fn finish_focus(&mut self) -> Result<()> {
        let Some((key, field)) = &self.pending_focus else {
            return Ok(());
        };
        if self.confirming_focus
            && (!self.initial_name.get()
                || self
                    .input
                    .active_text
                    .borrow()
                    .as_ref()
                    .is_some_and(|(active, _)| active == key))
        {
            self.pending_focus = None;
            self.pending_selection = None;
            self.confirming_focus = false;
            return Ok(());
        }
        if field.cast::<IFrameworkElement>()?.ActualWidth()? <= 0.0
            || !self.owner.foreground()
            || !field.Focus(FocusState::Keyboard)?
        {
            return Ok(());
        }
        if let Some((start, length)) = self.pending_selection
            && let Ok(editor) = field.cast::<ITextBox>()
        {
            editor.Select(start, length)?;
        }
        // Focus() can return true before the queued activation has
        // finished assigning focus. Confirm it on the next dispatcher turn.
        #[cfg(feature = "native-capture")]
        if !self.confirming_focus {
            eprintln!("archive assistant: requested focus for row {key}");
        }
        if self.initial_name.get() && self.pending_selection.is_some() {
            self.confirming_focus = true;
        } else {
            self.pending_focus = None;
            self.pending_selection = None;
        }
        Ok(())
    }

    fn render(&mut self, form: &Form, before: Option<&Form>, compact: bool) -> Result<()> {
        let assistant = form.assistant.as_ref().expect("New Archive assistant");
        let page = form.current().expect("visible New Archive page");
        let step = before.is_none_or(|old| {
            old.title != form.title
                || old.page != form.page
                || old.brief().is_some() != form.brief().is_some()
        });
        if step {
            self.initial_name
                .set(form.brief().is_some() && self.input.accept_files.get());
        }
        let ready = self.initial_name.get()
            && assistant.can_finish
            && before
                .and_then(|old| old.assistant.as_ref())
                .is_some_and(|old| !old.can_finish);
        if before.is_none_or(|old| old.title != form.title) {
            self.window.SetTitle(&form.title)?;
        }
        part::<ITextBlock>(&self.shell, "Question")?.SetText(&page.question)?;
        part::<ITextBlock>(&self.shell, "Status")?.SetText(&form.spoken_status())?;
        let enabled = !assistant.locked;
        let steps: ISelector = part(&self.shell, "Steps")?;
        steps
            .cast::<IUIElement>()?
            .SetVisibility(visibility(form.pages.len() > 1))?;
        steps.cast::<IControl>()?.SetIsEnabled(enabled)?;
        if before.is_none_or(|old| {
            old.pages
                .iter()
                .map(|p| &p.title)
                .ne(form.pages.iter().map(|p| &p.title))
        }) {
            let items = steps
                .cast::<IItemsControl>()?
                .Items()?
                .cast::<IVector<IInspectable>>()?;
            items.Clear()?;
            for page in &form.pages {
                items.Append(&string(&page.title)?)?;
            }
        }
        steps.SetSelectedIndex(form.page as i32)?;
        for (name, title, allowed) in [
            ("Detail", form.detail_button().map(|(title, _)| title), true),
            (
                "Back",
                (form.page > 0).then_some(assistant.back.as_str()),
                true,
            ),
            (
                "Forward",
                form.next_page().map(|_| assistant.forward.as_str()),
                true,
            ),
            (
                "Finish",
                Some(assistant.finish.as_str()),
                assistant.can_finish,
            ),
        ] {
            let element: IUIElement = part(&self.shell, name)?;
            element.SetVisibility(visibility(title.is_some()))?;
            if let Some(title) = title {
                element
                    .cast::<IContentControl>()?
                    .SetContent(&string(title)?)?;
                element
                    .cast::<IControl>()?
                    .SetIsEnabled(enabled && allowed)?;
            }
        }
        if !step
            && !ready
            && compact == self.compact
            && before.and_then(Form::current) == Some(page)
        {
            return Ok(());
        }
        let editing = self.input.active_text.take().filter(|_| !step);
        self.compact = compact;
        self.rows.clear();
        let pending = self.pending_focus.take().map(|(key, _)| key);
        self.confirming_focus = false;
        if step || editing.is_some() {
            self.pending_selection = None;
        }
        let secondary = !compact
            && (form.brief().is_some() || !self.input.accept_files.get())
            && page
                .rows
                .iter()
                .any(|row| matches!(row.control, arcforge_form::Control::Text { .. }));
        let options: IPanel = part(&self.shell, "Options")?;
        options
            .cast::<IUIElement>()?
            .SetVisibility(visibility(secondary))?;
        let left = part::<IPanel>(&self.shell, "Sources")?.Children()?;
        let right = options.Children()?;
        left.Clear()?;
        right.Clear()?;
        let name = assistant.brief.as_ref().map(|brief| brief.focus);
        let restore = self.input.restore.take();
        let wanted = if step || (ready && editing.is_none()) {
            form.brief().and(name)
        } else {
            editing
                .as_ref()
                .map(|(key, _)| *key)
                .or(restore)
                .or(pending)
        };
        #[cfg(feature = "native-capture")]
        eprintln!(
            "archive assistant: new rows, page changed={step}, ready={ready}, requested row={wanted:?}"
        );
        let mut target = &left;
        for row in &page.rows {
            if secondary && name == Some(row.key) {
                target = &right;
            }
            settings::assistant_row(
                target,
                row,
                &self.input,
                &mut self.rows,
                wanted,
                &mut self.pending_focus,
            )
            .inspect_err(|error| eprintln!("arcforge: assistant row {}: {error}", row.key))?;
        }
        if let Some((key, field)) = &self.pending_focus {
            if let Some((draft_key, draft)) = editing
                && *key == draft_key
                && let Ok(editor) = field.cast::<ITextBox>()
            {
                // Enumeration can finish while the name is being typed. A
                // refreshed list must not undo an uncommitted text edit.
                editor.SetText(&draft.Text()?)?;
                self.pending_selection = Some((draft.SelectionStart()?, draft.SelectionLength()?));
            } else if (step || ready)
                && Some(*key) == name
                && let Ok(editor) = field.cast::<ITextBox>()
            {
                let text = editor.Text()?;
                let prefix = text
                    .rsplit_once('.')
                    .map_or(text.as_str(), |(stem, _)| stem);
                self.pending_selection = Some((0, prefix.encode_utf16().count() as i32));
            }
        } else if step && form.pages.len() > 1 {
            steps
                .cast::<IUIElement>()?
                .Focus(FocusState::Programmatic)?;
        }
        Ok(())
    }
}

fn visibility(shown: bool) -> Visibility {
    if shown {
        Visibility::Visible
    } else {
        Visibility::Collapsed
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.input.closing.set(true);
        self.events.clear();
        self.rows.clear();
        // SAFETY: The parent outlives this panel. Restore only a window
        // that this panel disabled, before closing its active child.
        if self.disabled {
            unsafe {
                EnableWindow(self.parent.get() as _, 1);
                if self.owner.foreground() {
                    SetForegroundWindow(self.parent.get() as _);
                }
            }
        }
        let _ = self.window.Close();
    }
}
