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
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_registry, wl_seat,
    wl_surface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
};

const URI_LIST: &str = "text/uri-list";
const TRANSFER_LIMIT: Duration = Duration::from_secs(60);
const PIPE_LIMIT: Duration = Duration::from_secs(3);

pub struct Origin {
    pub seat: wl_seat::WlSeat,
    pub surface: wl_surface::WlSurface,
    pub serial: u32,
}

pub struct PreparedFiles {
    pub paths: Vec<PathBuf>,
    /// Retain the copies before a receiver can read a path.
    pub hand_off: Box<dyn FnOnce() -> Result<(), String> + Send>,
}

pub struct Request {
    pub origin: Origin,
    pub prepare: Box<dyn FnOnce() -> Result<PreparedFiles, String> + Send>,
    pub canceled: Box<dyn Fn() -> bool + Send>,
    pub complete: Box<dyn FnOnce(Result<bool, String>) + Send>,
}

/// The worker reuses the event queue and registry for successive drags. Winit
/// reads the shared socket independently while this worker prepares a copy.
pub struct ArchiveDrag(Sender<Request>);

impl ArchiveDrag {
    pub fn spawn(connection: Connection) -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("arcforge-wayland-drag".into())
            .spawn(move || {
                let ready = setup(&connection);
                match ready {
                    Ok((manager, mut queue)) => {
                        for request in jobs {
                            deliver(&manager, &mut queue, request);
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
    manager: &wl_data_device_manager::WlDataDeviceManager,
    queue: &mut EventQueue<Offer>,
    request: Request,
) {
    let Request {
        origin,
        prepare,
        canceled,
        complete,
    } = request;
    let handle = queue.handle();
    let device = manager.get_data_device(&origin.seat, &handle, ());
    let source = manager.create_data_source(&handle, ());
    source.offer(URI_LIST.into());
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    device.start_drag(Some(&source), &origin.surface, None, origin.serial);
    let mut offer = Offer::new(source.clone());

    eprintln!("wayland archive drag: offer {}", origin.serial);
    let result = run_offer(queue, &mut offer, prepare, &*canceled);
    eprintln!("wayland archive drag: finished {result:?}");
    source.destroy();
    device.release();
    let _ = queue.flush();
    complete(result);
}

fn run_offer(
    queue: &mut EventQueue<Offer>,
    offer: &mut Offer,
    prepare: Box<dyn FnOnce() -> Result<PreparedFiles, String> + Send>,
    canceled: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let started = Instant::now();
    let mut prepare = Some(prepare);
    let mut payload = None;
    while !canceled() {
        queue.flush().map_err(|err| err.to_string())?;
        queue
            .dispatch_pending(offer)
            .map_err(|err| err.to_string())?;
        if let Some(result) = offer.finished {
            return Ok(result && payload.is_some());
        }
        // A physical release alone does not establish that the receiver
        // accepted the file format and the Copy operation.
        if offer.released && offer.accepts_uri && offer.copy_action && !offer.requests.is_empty() {
            if let Some(prepare) = prepare.take() {
                let files = prepare()?;
                let mut uris = String::new();
                for path in &files.paths {
                    uris.push_str(&crate::file_uri(path)?);
                    uris.push_str("\r\n");
                }
                if canceled() {
                    return Ok(false);
                }
                (files.hand_off)()?;
                payload = Some(uris);
            }
            if let Some(uris) = &payload {
                for fd in std::mem::take(&mut offer.requests) {
                    match write_payload(fd, uris.as_bytes()) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
                        Err(error) => return Err(error.to_string()),
                    }
                }
            }
        }
        if started.elapsed() > TRANSFER_LIMIT {
            return Err("File transfer did not finish in the compositor".into());
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(false)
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
delegate_noop!(Offer: ignore wl_data_offer::WlDataOffer);

impl Dispatch<wl_data_device::WlDataDevice, ()> for Offer {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                id: Some(offer), ..
            }
            | wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(Offer, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ())
    ]);
}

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
