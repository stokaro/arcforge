//! Send file URLs on the compositor connection that owns the initiating press.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use async_io::{Async, Timer};
use futures_lite::{future, io::AsyncWriteExt};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_data_device::WlDataDevice, wl_data_device_manager, wl_data_source, wl_registry, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};

const URI_LIST: &str = "text/uri-list";
const TRANSFER_LIMIT: Duration = Duration::from_secs(60);
const PIPE_LIMIT: Duration = Duration::from_secs(3);

pub struct Origin {
    pub surface: wl_surface::WlSurface,
    pub serial: u32,
}

/// Whether the receiver has been given paths to the files after they were written.
#[derive(Clone, Copy)]
pub enum FileListDelivery {
    Unsent,
    Sent,
}

type HandOff = Box<dyn FnOnce(FileListDelivery) -> Result<(), String> + Send>;

pub struct PreparedFiles {
    pub paths: Vec<PathBuf>,
    /// Record the accepted drop. Keep previously shared files if recording fails.
    pub hand_off: HandOff,
}

/// A stopped writer returns `Ok(None)`. A failed writer retains its error.
pub type PrepareFiles = Box<dyn FnOnce() -> Result<Option<PreparedFiles>, String> + Send>;

pub struct Request {
    pub trace: bool,
    pub origin: Origin,
    pub prepare: PrepareFiles,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
    /// Write the files for a receiver that asks for the list during
    /// motion, rather than only after the drop.
    pub early: bool,
}

/// The worker reuses the event queue and registry for successive drags. Winit
/// reads the shared socket independently while this worker prepares a copy.
pub struct ArchiveDrag(Sender<Request>);

impl ArchiveDrag {
    pub fn spawn<Device: AsRef<WlDataDevice> + Send + 'static>(
        connection: Connection,
        drag_device: impl Fn(&wl_surface::WlSurface, u32) -> Result<Device, String> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("arcforge-wayland-drag".into())
            .spawn(move || {
                let ready = setup(&connection);
                match ready {
                    Ok((manager, mut queue)) => {
                        for request in jobs {
                            if (request.canceled)() {
                                (request.complete)(Ok(false));
                                continue;
                            }
                            match drag_device(&request.origin.surface, request.origin.serial) {
                                Ok(device) if device.as_ref().is_alive() => {
                                    deliver(device.as_ref(), &manager, &mut queue, request);
                                }
                                Ok(_) => (request.complete)(Err(
                                    "The Wayland clipboard device closed before the drag started."
                                        .into(),
                                )),
                                Err(error) => (request.complete)(Err(error)),
                            }
                        }
                    }
                    Err(error) => {
                        if let Ok(request) = jobs.recv() {
                            (request.complete)(Err(error));
                        }
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub fn start(&self, request: Request) -> bool {
        self.0.send(request).is_ok()
    }
}

fn setup(
    connection: &Connection,
) -> Result<
    (
        wl_data_device_manager::WlDataDeviceManager,
        EventQueue<Offer>,
    ),
    String,
> {
    let (globals, queue) =
        registry_queue_init::<Offer>(connection).map_err(|error| error.to_string())?;
    let manager = globals
        .bind(&queue.handle(), 3..=3, ())
        .map_err(|error| error.to_string())?;
    Ok((manager, queue))
}

fn deliver(
    device: &WlDataDevice,
    manager: &wl_data_device_manager::WlDataDeviceManager,
    queue: &mut EventQueue<Offer>,
    request: Request,
) {
    let Request {
        origin,
        prepare,
        canceled,
        complete,
        trace,
        early,
    } = request;
    if canceled() {
        complete(Ok(false));
        return;
    }
    let handle = queue.handle();
    let source = manager.create_data_source(&handle, ());
    source.offer(URI_LIST.into());
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    device.start_drag(Some(&source), &origin.surface, None, origin.serial);
    let mut offer = Offer::new(source.clone());

    if trace {
        eprintln!("wayland archive drag: offer {}", origin.serial);
    }
    let result = run_offer(&mut offer, prepare, early, &*canceled, |offer| {
        queue.flush().map_err(|err| err.to_string())?;
        queue
            .dispatch_pending(offer)
            .map(|_| ())
            .map_err(|err| err.to_string())
    });
    if trace {
        let message = format!("wayland archive drag: finished {result:?}");
        eprintln!("{message}");
    }
    source.destroy();
    let _ = queue.flush();
    complete(result);
}

/// Answer the receiver's requests for the file list. Most receivers ask
/// after the drop. A GTK 3 receiver such as Thunar asks while the pointer is
/// over it and refuses the drop until it has the list, and the compositor
/// delivers the drop without waiting for the source, so the files must exist
/// before the list names them. With `early`, such a request makes the files
/// be written then. A released, accepted Copy commits an already delivered
/// list even if the receiver declines later. A hover alone is reversible.
fn run_offer(
    offer: &mut Offer,
    prepare: PrepareFiles,
    mut early: bool,
    canceled: &dyn Fn() -> bool,
    mut dispatch_pending: impl FnMut(&mut Offer) -> Result<(), String>,
) -> Result<bool, String> {
    let started = Instant::now();
    let mut prepare = Some(prepare);
    let mut staged = None;
    // Written but not yet kept: the hand-off keeps them, dropping removes them.
    let mut pending: Option<HandOff> = None;
    let mut early_error = None;
    let mut payload = None;
    let mut delivered = false;
    while !canceled() {
        dispatch_pending(offer)?;
        // A release alone does not establish that the receiver accepted
        // the URI list and Copy. Once it has both, it can open the paths
        // without requesting another list. Process this before a possible
        // Cancelled in the same dispatch, and still report the refusal.
        let dropped = offer.released && offer.accepts_uri && offer.copy_action;
        if dropped
            && delivered
            && let Some(hand_off) = pending.take()
        {
            hand_off(FileListDelivery::Sent)?;
        }
        if let Some(result) = offer.finished {
            return Ok(result && delivered && pending.is_none());
        }
        if started.elapsed() > TRANSFER_LIMIT {
            return Err("File transfer did not finish in the compositor".into());
        }
        let asked_early = early && !offer.released;
        if (dropped || asked_early) && !offer.requests.is_empty() {
            if dropped && let Some(error) = early_error.take() {
                return Err(error);
            }
            if let Some(prepare) = prepare.take() {
                staged = Some(match prepare() {
                    Ok(Some(files)) => Ok(files),
                    Ok(None) => return Ok(false),
                    Err(error) if dropped => return Err(error),
                    Err(error) => Err(error),
                });
                // Extraction can take long enough for the compositor to cancel.
                // Dispatch again while the staged files still clean up on drop.
                continue;
            }
            if let Some(files) = staged.take() {
                match files {
                    Ok(files) => {
                        let mut uris = String::new();
                        for path in &files.paths {
                            uris.push_str(&crate::file_uri(path)?);
                            uris.push_str("\r\n");
                        }
                        payload = Some(uris);
                        pending = Some(files.hand_off);
                    }
                    // Reported only if the drop goes on; the receiver's read
                    // ends without a list, so it refuses the drop.
                    Err(error) if !dropped => {
                        early_error = Some(error);
                        early = false;
                        offer.requests.clear();
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            if dropped && let Some(hand_off) = pending.take() {
                if canceled() {
                    return Ok(false);
                }
                // An early delivery has already been handed off above.
                hand_off(FileListDelivery::Unsent)?;
            }
            if let Some(uris) = &payload {
                for fd in std::mem::take(&mut offer.requests) {
                    match write_payload(fd, uris.as_bytes()) {
                        Ok(()) => delivered = true,
                        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
                        Err(error) => return Err(error.to_string()),
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    // Once a receiver has the list and the files have been handed off,
    // a late local Stop cannot retract them. A hover read alone is reversible.
    Ok(delivered && pending.is_none())
}

fn write_payload(fd: OwnedFd, bytes: &[u8]) -> std::io::Result<()> {
    let mut pipe = Async::new(File::from(fd))?;
    future::block_on(future::race(pipe.write_all(bytes), async {
        Timer::after(PIPE_LIMIT).await;
        Err(std::io::ErrorKind::TimedOut.into())
    }))
}

struct Offer {
    source: wl_data_source::WlDataSource,
    released: bool,
    accepts_uri: bool,
    copy_action: bool,
    requests: Vec<OwnedFd>,
    finished: Option<bool>,
}

impl Offer {
    fn new(source: wl_data_source::WlDataSource) -> Self {
        Self {
            source,
            released: false,
            accepts_uri: false,
            copy_action: false,
            requests: Vec::new(),
            finished: None,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Offer {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Offer: ignore wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<wl_data_source::WlDataSource, ()> for Offer {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if source != &state.source || state.finished.is_some() {
            return;
        }
        match event {
            wl_data_source::Event::Target { mime_type } => {
                state.accepts_uri = mime_type.as_deref() == Some(URI_LIST);
            }
            wl_data_source::Event::Action { dnd_action } => {
                state.copy_action =
                    dnd_action == WEnum::Value(wl_data_device_manager::DndAction::Copy);
            }
            wl_data_source::Event::DndDropPerformed => state.released = true,
            wl_data_source::Event::Send { mime_type, fd }
                if mime_type == URI_LIST && state.requests.len() < 4 =>
            {
                state.requests.push(fd)
            }
            wl_data_source::Event::DndFinished => state.finished = Some(true),
            wl_data_source::Event::Cancelled => state.finished = Some(false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wayland_client::Proxy;

    use super::*;

    #[test]
    fn a_compositor_cancel_during_preparation_keeps_the_result_private() {
        let (display_pipe, _server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(display_pipe).unwrap();
        let source = wl_data_source::WlDataSource::inert(connection.backend().downgrade());
        let mut offer = Offer::new(source.clone());
        let (writer, _reader) = UnixStream::pair().unwrap();
        offer.released = true;
        offer.accepts_uri = true;
        offer.copy_action = true;
        offer.requests.push(writer.into());

        let prepared = Arc::new(AtomicBool::new(false));
        let preparing = Arc::clone(&prepared);
        let queue = connection.new_event_queue();
        let result = run_offer(
            &mut offer,
            Box::new(move || {
                preparing.store(true, Ordering::Relaxed);
                Ok(Some(PreparedFiles {
                    paths: vec![PathBuf::from("/private/Extracted")],
                    hand_off: Box::new(|_| panic!("a canceled offer retained the staged files")),
                }))
            }),
            false,
            &|| false,
            |state| {
                if prepared.load(Ordering::Relaxed) {
                    Offer::event(
                        state,
                        &source,
                        wl_data_source::Event::Cancelled,
                        &(),
                        &connection,
                        &queue.handle(),
                    );
                }
                Ok(())
            },
        );
        assert_eq!(result, Ok(false));
        assert!(prepared.load(Ordering::Relaxed));
    }

    /// Files whose hand-off and removal the test can see, as the
    /// workspace's copies are kept by the hand-off and removed when dropped.
    struct Copies {
        handed: Arc<AtomicBool>,
        removed: Arc<AtomicBool>,
    }

    impl Drop for Copies {
        fn drop(&mut self) {
            if !self.handed.load(Ordering::Relaxed) {
                self.removed.store(true, Ordering::Relaxed);
            }
        }
    }

    struct Scene {
        _server: UnixStream,
        connection: Connection,
        source: wl_data_source::WlDataSource,
        offer: Offer,
        reader: UnixStream,
        prepared: Arc<AtomicBool>,
        handed: Arc<AtomicBool>,
        removed: Arc<AtomicBool>,
    }

    /// A receiver that asked for the list while the pointer is over it,
    /// before any release.
    fn asked_during_motion() -> Scene {
        let (display_pipe, server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(display_pipe).unwrap();
        let source = wl_data_source::WlDataSource::inert(connection.backend().downgrade());
        let mut offer = Offer::new(source.clone());
        let (writer, reader) = UnixStream::pair().unwrap();
        offer.requests.push(writer.into());
        Scene {
            _server: server,
            connection,
            source,
            offer,
            reader,
            prepared: Arc::new(AtomicBool::new(false)),
            handed: Arc::new(AtomicBool::new(false)),
            removed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn prepare(scene: &Scene) -> PrepareFiles {
        let prepared = Arc::clone(&scene.prepared);
        let copies = Copies {
            handed: Arc::clone(&scene.handed),
            removed: Arc::clone(&scene.removed),
        };
        Box::new(move || {
            prepared.store(true, Ordering::Relaxed);
            Ok(Some(PreparedFiles {
                paths: vec![PathBuf::from("/private/copy-1/entry/Notes.txt")],
                hand_off: Box::new(move |_| {
                    copies.handed.store(true, Ordering::Relaxed);
                    drop(copies);
                    Ok(())
                }),
            }))
        })
    }

    fn send(scene: &Scene, state: &mut Offer, event: wl_data_source::Event) {
        let queue = scene.connection.new_event_queue();
        Offer::event(
            state,
            &scene.source,
            event,
            &(),
            &scene.connection,
            &queue.handle(),
        );
    }

    fn received(reader: &mut UnixStream) -> String {
        use std::io::Read;
        reader.set_nonblocking(true).unwrap();
        let mut text = String::new();
        let _ = reader.read_to_string(&mut text);
        text
    }

    #[test]
    fn stop_after_the_list_was_delivered_cannot_undo_the_handoff() {
        let mut scene = asked_during_motion();
        scene.offer.released = true;
        scene.offer.accepts_uri = true;
        scene.offer.copy_action = true;
        let files = prepare(&scene);
        let handed = scene.handed.clone();
        let result = run_offer(
            &mut scene.offer,
            files,
            false,
            &|| handed.load(Ordering::Relaxed),
            |_| Ok(()),
        );
        assert_eq!(
            received(&mut scene.reader),
            "file:///private/copy-1/entry/Notes.txt\r\n"
        );
        assert_eq!(result, Ok(true));
        assert!(!scene.removed.load(Ordering::Relaxed));
    }

    #[test]
    fn stop_during_a_failed_write_does_not_hide_the_failure() {
        let mut scene = asked_during_motion();
        scene.offer.released = true;
        scene.offer.accepts_uri = true;
        scene.offer.copy_action = true;
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let write = Box::new(move || {
            flag.store(true, Ordering::Relaxed);
            Err("No space left on device".to_owned())
        });
        let result = run_offer(
            &mut scene.offer,
            write,
            false,
            &|| stopped.load(Ordering::Relaxed),
            |_| Ok(()),
        );
        assert_eq!(result, Err("No space left on device".to_owned()));
    }

    // Thunar on Wayland asks during motion and refuses the drop until it has
    // the list; the files must exist before the list names them.
    #[test]
    fn a_receiver_that_asks_during_motion_gets_written_files_kept_after_its_drop() {
        let mut scene = asked_during_motion();
        let files = prepare(&scene);
        let mut reader = scene.reader.try_clone().unwrap();
        let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
        let mut list = String::new();
        let result = run_offer(&mut offer, files, true, &|| false, |state| {
            if list.is_empty() {
                list = received(&mut reader);
                if !list.is_empty() {
                    assert!(
                        !scene.handed.load(Ordering::Relaxed),
                        "handed off before the drop"
                    );
                    let uri = wl_data_source::Event::Target {
                        mime_type: Some(URI_LIST.into()),
                    };
                    send(&scene, state, uri);
                    let copy = WEnum::Value(wl_data_device_manager::DndAction::Copy);
                    send(
                        &scene,
                        state,
                        wl_data_source::Event::Action { dnd_action: copy },
                    );
                    send(&scene, state, wl_data_source::Event::DndDropPerformed);
                    send(&scene, state, wl_data_source::Event::DndFinished);
                }
            }
            Ok(())
        });
        assert_eq!(result, Ok(true));
        assert_eq!(list, "file:///private/copy-1/entry/Notes.txt\r\n");
        assert!(scene.handed.load(Ordering::Relaxed));
        assert!(!scene.removed.load(Ordering::Relaxed));
    }

    #[test]
    fn an_accepted_prefetch_keeps_its_files_if_recording_the_handoff_fails() {
        for requests_again in [false, true] {
            let mut scene = asked_during_motion();
            let copies = Copies {
                handed: Arc::clone(&scene.handed),
                removed: Arc::clone(&scene.removed),
            };
            let mut reader = scene.reader.try_clone().unwrap();
            let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
            let mut list = String::new();
            let result = run_offer(
                &mut offer,
                Box::new(move || {
                    Ok(Some(PreparedFiles {
                        paths: vec![PathBuf::from("/private/copy/Notes.txt")],
                        hand_off: Box::new(move |delivery| {
                            if matches!(delivery, FileListDelivery::Sent) {
                                copies.handed.store(true, Ordering::Relaxed);
                            }
                            drop(copies);
                            Err("Could not write the recovery record".into())
                        }),
                    }))
                }),
                true,
                &|| false,
                |state| {
                    if list.is_empty() {
                        list = received(&mut reader);
                        if !list.is_empty() {
                            state.accepts_uri = true;
                            state.copy_action = true;
                            send(&scene, state, wl_data_source::Event::DndDropPerformed);
                            if requests_again {
                                let (writer, _) = UnixStream::pair().unwrap();
                                state.requests.push(writer.into());
                            } else {
                                send(&scene, state, wl_data_source::Event::DndFinished);
                            }
                        }
                    }
                    Ok(())
                },
            );
            assert_eq!(list, "file:///private/copy/Notes.txt\r\n");
            assert_eq!(result, Err("Could not write the recovery record".into()));
            assert!(!scene.removed.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn only_a_released_copy_keeps_hover_files_after_a_late_refusal() {
        for (release, selected, batch, keep) in [
            (true, true, true, true),
            (true, true, false, true),
            (true, false, true, false),
            (false, true, true, false),
        ] {
            let mut scene = asked_during_motion();
            let files = prepare(&scene);
            let mut reader = scene.reader.try_clone().unwrap();
            let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
            let mut sent = false;
            let result = run_offer(&mut offer, files, true, &|| false, |state| {
                if !sent && !received(&mut reader).is_empty() {
                    state.accepts_uri = true;
                    state.copy_action = selected;
                    if release {
                        send(&scene, state, wl_data_source::Event::DndDropPerformed);
                    }
                    sent = true;
                    if !batch {
                        return Ok(());
                    }
                }
                if sent {
                    send(&scene, state, wl_data_source::Event::Cancelled);
                }
                Ok(())
            });
            assert_eq!(result, Ok(false), "no confirmation from the receiver");
            assert_eq!(scene.handed.load(Ordering::Relaxed), keep);
            assert_eq!(scene.removed.load(Ordering::Relaxed), !keep);
        }
    }

    #[test]
    fn files_written_during_motion_are_removed_when_the_drag_is_canceled() {
        let mut scene = asked_during_motion();
        let files = prepare(&scene);
        let mut reader = scene.reader.try_clone().unwrap();
        let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
        let result = run_offer(&mut offer, files, true, &|| false, |state| {
            if !received(&mut reader).is_empty() {
                send(&scene, state, wl_data_source::Event::Cancelled);
            }
            Ok(())
        });
        assert_eq!(result, Ok(false));
        assert!(scene.prepared.load(Ordering::Relaxed));
        assert!(!scene.handed.load(Ordering::Relaxed));
        assert!(scene.removed.load(Ordering::Relaxed));
    }

    #[test]
    fn a_selection_not_written_early_waits_for_the_drop() {
        let mut scene = asked_during_motion();
        let files = prepare(&scene);
        let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
        let mut rounds = 0;
        let result = run_offer(&mut offer, files, false, &|| false, |state| {
            rounds += 1;
            if rounds == 20 {
                send(&scene, state, wl_data_source::Event::Cancelled);
            }
            Ok(())
        });
        assert_eq!(result, Ok(false));
        assert!(!scene.prepared.load(Ordering::Relaxed));
        assert!(received(&mut scene.reader).is_empty());
    }

    // A failure to write early is reported only if the drop goes on.
    #[test]
    fn a_failure_to_write_during_motion_is_reported_only_after_a_drop() {
        for dropped in [false, true] {
            let mut scene = asked_during_motion();
            let mut offer = std::mem::replace(&mut scene.offer, Offer::new(scene.source.clone()));
            let mut reader = scene.reader.try_clone().unwrap();
            let mut closed = false;
            let result = run_offer(
                &mut offer,
                Box::new(|| Err("Enter the archive's password first.".into())),
                true,
                &|| false,
                |state| {
                    // The receiver's read ends without a list.
                    if !closed && state.requests.is_empty() && received(&mut reader).is_empty() {
                        closed = true;
                        if dropped {
                            let uri = wl_data_source::Event::Target {
                                mime_type: Some(URI_LIST.into()),
                            };
                            send(&scene, state, uri);
                            let copy = WEnum::Value(wl_data_device_manager::DndAction::Copy);
                            send(
                                &scene,
                                state,
                                wl_data_source::Event::Action { dnd_action: copy },
                            );
                            send(&scene, state, wl_data_source::Event::DndDropPerformed);
                            let (writer, _) = UnixStream::pair().unwrap();
                            state.requests.push(writer.into());
                        } else {
                            send(&scene, state, wl_data_source::Event::Cancelled);
                        }
                    }
                    Ok(())
                },
            );
            if dropped {
                assert_eq!(result, Err("Enter the archive's password first.".into()));
            } else {
                assert_eq!(result, Ok(false));
            }
        }
    }
}
