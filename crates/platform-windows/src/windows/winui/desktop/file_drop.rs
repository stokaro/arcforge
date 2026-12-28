//! Accept real file system items from Explorer. Never acknowledge Move.
//! The dispatcher polls storage resolution without blocking a window.

use super::super::bindings::*;
use super::{Action, Input, Local};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use xaml_core::{EventRevoker, Interface, Result};
use xaml_future::{AsyncStatus, IAsyncOperation};

pub(super) struct Pending {
    revision: u64,
    request: IAsyncOperation<xaml_collections::IVectorView<IStorageItem>>,
    started: Instant,
    event: IDragEventArgs,
    deferral: IDragOperationDeferral,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.request.Status() == Ok(AsyncStatus::Started) {
            let _ = self.request.Cancel();
        }
        let _ = self.deferral.Complete();
    }
}

fn offered(input: &Input, event: &IDragEventArgs) -> Result<Option<IDataPackageView>> {
    if input.preferences.get()
        || input.editing.get().is_some()
        || input.closing.get()
        || input.pending_drop.borrow().is_some()
        || event.AllowedOperations()?.0 & DataPackageOperation::Copy.0 == 0
    {
        return Ok(None);
    }
    let view: IDataPackageView = event.DataView()?.cast()?;
    Ok(view
        .Contains(&StandardDataFormats::StorageItems()?)?
        .then_some(view))
}

fn receive(input: &Input, event: IDragEventArgs) -> Result<()> {
    event.SetHandled(true)?;
    event.SetAcceptedOperation(DataPackageOperation::None)?;
    if let Some(view) = offered(input, &event)?
        && let Some(revision) = input.listing.borrow().as_ref().map(|list| list.revision)
    {
        let request = view.GetStorageItemsAsync()?;
        let deferral = event.GetDeferral()?.cast()?;
        input.pending_drop.replace(Some(Pending {
            revision,
            request,
            started: Instant::now(),
            event,
            deferral,
        }));
    }
    Ok(())
}

pub(super) fn listen(
    target: &IUIElement,
    input: &Rc<Input>,
    events: &mut Vec<EventRevoker>,
) -> Result<()> {
    let drag = Local::new(Rc::clone(input));
    events.push(target.DragOver(move |_, args| {
        if let (Some(input), Some(args)) = (drag.get(), args.as_ref())
            && let Ok(event) = args.cast::<IDragEventArgs>()
        {
            let operation = if let Ok(Some(_)) = offered(input, &event) {
                DataPackageOperation::Copy
            } else {
                DataPackageOperation::None
            };
            let _ = event.SetAcceptedOperation(operation);
            let _ = event.SetHandled(true);
        }
    })?);
    let drop = Local::new(Rc::clone(input));
    events.push(target.Drop(move |_, args| {
        if let (Some(input), Some(args)) = (drop.get(), args.as_ref())
            && let Err(error) = args.cast().and_then(|event| receive(input, event))
        {
            eprintln!("arcforge: WinUI drop: {error}");
            input.send(Action::DropFailed);
        }
    })?);
    Ok(())
}

pub(super) fn poll(input: &Input, actions: &mut Vec<Action>) -> Result<()> {
    let Some(pending) = input.pending_drop.take() else {
        return Ok(());
    };
    if input.preferences.get()
        || input.editing.get().is_some()
        || input.listing.borrow().as_ref().map(|list| list.revision) != Some(pending.revision)
    {
        return Ok(());
    }
    match pending.request.Status()? {
        AsyncStatus::Started if pending.started.elapsed() < Duration::from_secs(30) => {
            input.pending_drop.replace(Some(pending));
        }
        AsyncStatus::Completed => {
            let items = pending.request.GetResults()?;
            let mut paths = Vec::new();
            for index in 0..items.Size()? {
                let name = items.GetAt(index)?.Path()?;
                // The binding converts UTF-16 to a lossy string. Avoid
                // opening a different item under a replacement character.
                if name.contains(['\0', char::REPLACEMENT_CHARACTER])
                    || !std::path::Path::new(&name).is_absolute()
                {
                    actions.push(Action::DropFailed);
                    return Ok(());
                }
                paths.push(PathBuf::from(name));
            }
            if !paths.is_empty() {
                pending
                    .event
                    .SetAcceptedOperation(DataPackageOperation::Copy)?;
                actions.push(Action::DropFiles(pending.revision, paths));
            }
        }
        _ => actions.push(Action::DropFailed),
    }
    Ok(())
}
