//! Files dragged onto the window on Wayland, which winit 0.30 does not
//! report (it does on X11, Windows and macOS).
//!
//! A drag is told to every `wl_data_device` of the client whose window it
//! is over, so this makes one on winit's own connection, with a queue and a
//! thread of its own, as damascene's host reads the display's colours
//! (`damascene-winit-wgpu`, `wayland_color.rs`). The connection is shared:
//! a request the protocol forbids would end the whole window, so
//! [`Offer::taken`] says when `finish` may be sent.
//!
//! The window takes a drop anywhere, so where the pointer is does not
//! matter. The files come as a list of `file:` addresses.

use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Mutex;

use wayland_client::backend::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, event_created_child};
use winit::event_loop::OwnedDisplayHandle;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

use super::{Desk, Said};

const FILES: &str = "text/uri-list";
/// More than any list of files dropped by hand: what an ill-behaved source
/// can make this read.
const MOST_BYTES: u64 = 1 << 20;

/// Listens for drags for as long as the program runs. Not on Wayland, or
/// with a compositor that has no drags, this does nothing.
pub fn listen(display: OwnedDisplayHandle, desk: Desk) {
    std::thread::spawn(move || {
        let Ok(RawDisplayHandle::Wayland(raw)) = display.display_handle().map(|handle| handle.as_raw()) else { return };
        // SAFETY: the display is winit's, and `display`, which this thread
        // keeps until it ends (and the program's end ends it), keeps it
        // connected.
        let backend = unsafe { Backend::from_foreign_display(raw.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let Ok((globals, mut queue)) = registry_queue_init::<Drags>(&connection) else { return };
        let handle = queue.handle();
        let Ok(manager) = globals.bind::<WlDataDeviceManager, _, _>(&handle, 1..=3, ()) else { return };
        // One for each seat (a mouse and keyboard; nearly always one).
        let seats = globals.contents().with_list(|all| all.iter().filter(|global| global.interface == WlSeat::interface().name).map(|global| global.name).collect::<Vec<_>>());
        for name in seats {
            let seat: WlSeat = globals.registry().bind(name, 1, &handle, ());
            manager.get_data_device(&seat, &handle, ());
        }
        let mut drags = Drags { desk, over: None };
        while queue.blocking_dispatch(&mut drags).is_ok() {}
        // `display`, being the closure's, goes after all that uses it.
    });
}

struct Drags {
    desk: Desk,
    /// What is dragged over the window, and whether it is files. What is
    /// not is kept too, until it leaves: giving an offer up while the drag
    /// goes on ends the drag in wlroots, for a window beyond this one too.
    over: Option<(WlDataOffer, bool)>,
}

/// What is known of an offer: the kinds it comes in, and what a drop of it
/// would do.
#[derive(Default)]
struct Offer {
    kinds: Vec<String>,
    action: Option<DndAction>,
}

impl Offer {
    /// Whether the drop was agreed on, when the source is to be told that
    /// it is done with; telling it so otherwise is an error that ends the
    /// connection.
    fn taken(&self) -> bool {
        self.action.is_some_and(|action| action != DndAction::None)
    }
}

/// Reads the files dropped, and tells the source that they were.
fn receive(offer: &WlDataOffer, connection: &Connection) -> std::io::Result<Vec<PathBuf>> {
    let (from, to) = std::io::pipe()?;
    offer.receive(FILES.into(), to.as_fd());
    connection.flush().map_err(std::io::Error::other)?;
    // The source has its own copy: the list ends when it closes that.
    drop(to);
    let mut list = Vec::new();
    from.take(MOST_BYTES).read_to_end(&mut list)?;
    if offer.version() >= 3 && known(offer, Offer::taken) {
        offer.finish();
    }
    Ok(files(&list))
}

/// Reads what is known of `offer`.
fn known<T: Default>(offer: &WlDataOffer, read: impl FnOnce(&Offer) -> T) -> T {
    offer.data::<Mutex<Offer>>().and_then(|offer| offer.lock().ok().map(|offer| read(&offer))).unwrap_or_default()
}

impl Dispatch<WlDataDevice, ()> for Drags {
    fn event(drags: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), connection: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::Enter { serial, id: Some(offer), .. } => {
                let files = known(&offer, |offer| offer.kinds.iter().any(|kind| kind == FILES));
                offer.accept(serial, files.then(|| FILES.into()));
                if files {
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    drags.desk.say(Said::Hovering(true));
                }
                drags.over = Some((offer, files));
            }
            wl_data_device::Event::Leave => {
                if let Some((offer, _)) = drags.over.take() {
                    offer.destroy();
                    drags.desk.say(Said::Hovering(false));
                }
            }
            wl_data_device::Event::Drop => {
                let Some((offer, files)) = drags.over.take() else { return };
                drags.desk.say(Said::Hovering(false));
                if !files {
                    offer.destroy();
                    return;
                }
                // The source writes in its own time, or never: waited for on
                // a thread of its own, so that the next drag is still heard.
                let (desk, connection) = (drags.desk.clone(), connection.clone());
                std::thread::spawn(move || {
                    let dropped = receive(&offer, &connection);
                    offer.destroy();
                    let _ = connection.flush();
                    for path in dropped.into_iter().flatten() {
                        desk.say(Said::Dropped(path));
                    }
                });
            }
            // The clipboard, which damascene's host sees to.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(Drags, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Mutex::default()),
    ]);
}

impl Dispatch<WlDataOffer, Mutex<Offer>> for Drags {
    fn event(_: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, offer: &Mutex<Offer>, _: &Connection, _: &QueueHandle<Self>) {
        let Ok(mut offer) = offer.lock() else { return };
        match event {
            wl_data_offer::Event::Offer { mime_type } => offer.kinds.push(mime_type),
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(action) } => offer.action = Some(action),
            _ => {}
        }
    }
}

// Nothing these say is needed.
impl Dispatch<WlRegistry, GlobalListContents> for Drags {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlSeat, ()> for Drags {
    fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
wayland_client::delegate_noop!(Drags: WlDataDeviceManager);

/// The paths in a list of addresses (`text/uri-list`, RFC 2483): a line
/// each, those starting with `#` being comments. What is not a file of this
/// machine is left out.
fn files(list: &[u8]) -> Vec<PathBuf> {
    list.split(|&byte| byte == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line)).filter_map(path).collect()
}

/// The path in a `file:` address: `file:///a%20b`, with this machine's name
/// or `localhost` allowed before the path, or `file:/a%20b`.
fn path(address: &[u8]) -> Option<PathBuf> {
    let rest = address.strip_prefix(b"file:")?;
    let path = match rest.strip_prefix(b"//") {
        Some(named) => &named[named.iter().position(|&byte| byte == b'/')?..],
        None => rest,
    };
    if !path.starts_with(b"/") {
        return None;
    }
    let hex = |byte: Option<&u8>| byte.and_then(|&byte| (byte as char).to_digit(16)).map(|digit| digit as u8);
    let (mut bytes, mut at) = (Vec::with_capacity(path.len()), 0);
    while at < path.len() {
        if path[at] == b'%'
            && let (Some(high), Some(low)) = (hex(path.get(at + 1)), hex(path.get(at + 2)))
        {
            bytes.push(high * 16 + low);
            at += 3;
        } else {
            bytes.push(path[at]);
            at += 1;
        }
    }
    Some(OsString::from_vec(bytes).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(list: &str) -> Vec<String> {
        files(list.as_bytes()).into_iter().map(|path| path.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_list_of_files_is_read() {
        assert_eq!(read("file:///home/a/oven%20display%20mounts.3mf\r\nfile:///b.3mf\r\n"), ["/home/a/oven display mounts.3mf", "/b.3mf"]);
        assert_eq!(read("# two\nfile://localhost/a.3mf\nfile:/b.3mf"), ["/a.3mf", "/b.3mf"]);
        assert_eq!(read("file:///t%C3%A9l%C3%A9.3mf"), ["/télé.3mf"]);
    }

    #[test]
    fn what_is_no_file_here_is_left_out() {
        assert!(read("https://example.com/a.3mf\r\n\r\nfile://\r\nfile:relative.3mf\r\n").is_empty());
    }

    #[test]
    fn a_percent_that_encodes_nothing_stands_for_itself() {
        assert_eq!(read("file:///100%25.3mf\nfile:///50%.3mf\nfile:///5%zz\nfile:///%é"), ["/100%.3mf", "/50%.3mf", "/5%zz", "/%é"]);
    }
}
