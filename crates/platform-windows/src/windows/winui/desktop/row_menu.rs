//! ContextRequested covers mouse, pen, touch and keyboard requests. Resolve
//! the backing index before a recycled ListViewItem can change its content.

use std::{cell::Cell, rc::Rc};

use xaml_core::{EventRevoker, Interface, Result};

use super::super::{Local, bindings::*, menu};
use super::{Action, Input, MenuItem};

#[derive(Default)]
pub(super) struct RowMenu {
    events: Vec<EventRevoker>,
    chosen: Rc<Cell<Option<usize>>>,
    closed: Rc<Cell<bool>>,
    popup: Option<MenuFlyout>,
}

impl RowMenu {
    pub(super) fn listen(input: &Rc<Input>, element: &IUIElement) -> Result<EventRevoker> {
        let local = Local::new(Rc::clone(input));
        element.ContextRequested(move |sender, args| {
            if let (Some(input), Some(list), Some(event)) =
                (local.get(), sender.as_ref(), args.as_ref())
                && let Err(error) = request(input, list, event)
            {
                eprintln!("arcforge: WinUI context request: {error}");
            }
        })
    }

    pub(super) fn show(
        &mut self,
        list: &UIElement,
        point: Option<Point>,
        items: &[MenuItem],
    ) -> Result<()> {
        let flyout = MenuFlyout::new()?;
        self.events.clear();
        self.chosen.set(None);
        self.closed.set(false);
        menu::add_items(
            &flyout.Items()?,
            items,
            &mut 0,
            &self.chosen,
            &mut self.events,
        )?;
        let base = flyout.cast::<IFlyoutBase>()?;
        let local = Local::new(Rc::clone(&self.closed));
        self.events.push(base.Closed(move |_, _| {
            if let Some(closed) = local.get() {
                closed.set(true);
            }
        })?);
        if let Some(point) = point {
            flyout.ShowAt(list, point)?;
        } else {
            base.ShowAt(&list.cast::<FrameworkElement>()?)?;
        }
        self.popup = Some(flyout);
        Ok(())
    }

    pub(super) fn poll(&mut self, actions: &mut Vec<Action>) {
        // Click can follow Closed. Deliver the answer only after both events
        // have returned to the window's dispatcher.
        if self.closed.take() && self.popup.take().is_some() {
            self.events.clear();
            actions.push(Action::AnswerRowMenu(self.chosen.take()));
        }
    }
}

fn index_at_source(event: &ContextRequestedEventArgs) -> Option<usize> {
    let source = event
        .cast::<IRoutedEventArgs>()
        .ok()?
        .OriginalSource()
        .ok()?;
    let mut node = source.cast::<DependencyObject>().ok()?;
    loop {
        if node.cast::<IListViewItem>().is_ok() {
            let item = node.cast::<IContentControl>().ok()?.Content().ok()?;
            return item
                .cast::<IPropertyValue>()
                .ok()?
                .GetInt32()
                .ok()?
                .try_into()
                .ok();
        }
        node = VisualTreeHelper::GetParent(&node).ok()?;
    }
}

fn request(input: &Input, list: &UIElement, event: &ContextRequestedEventArgs) -> Result<()> {
    let mut position = Point { x: 0.0, y: 0.0 };
    let pointer = event.TryGetPosition(list, &mut position)?;
    let selector = list.cast::<ISelector>()?;
    let Some(index) = index_at_source(event).or_else(|| {
        if pointer {
            return None;
        }
        selector.SelectedIndex().ok()?.try_into().ok()
    }) else {
        return Ok(());
    };
    let Some(revision) = input
        .listing
        .borrow()
        .as_ref()
        .filter(|listing| index < listing.count)
        .map(|listing| listing.revision)
    else {
        return Ok(());
    };
    let selected = list.cast::<IListViewBase>()?.SelectedRanges()?;
    let mut contains = false;
    for i in 0..selected.Size()? {
        let range = selected.GetAt(i)?;
        let first = range.FirstIndex()?.max(0) as usize;
        if (first..first.saturating_add(range.Length()? as usize)).contains(&index) {
            contains = true;
            break;
        }
    }
    if !contains {
        selector.SetSelectedIndex(index as i32)?;
    }
    input.menu_point.set(pointer.then_some(position));
    input.send(Action::RowMenu(revision, index));
    event.SetHandled(true)
}
