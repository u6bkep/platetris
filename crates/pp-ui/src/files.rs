// Copied from fabric-cutting (crates/fc-ui/src/data/files.rs at ba38392)
// and cut down: nothing is uploaded here, a file is read into memory.

//! A file the user hands the app: dropped on the window, or chosen with
//! Browse… (`docs/design.md` section 8).
//!
//! In the browser the file stays with the host (`host/files.rs` keeps each
//! `File` under a number) until the app asks for its bytes; the app sees a
//! [`Picked`]: the number, the name and the size. Both a drop and a
//! Browse… reach the app as a `UiEventKind::FileDropped` event, routed to
//! the element under the pointer (a drop) or to the element that asked
//! (Browse…), whose `path` carries the [`Picked`] ([`Picked::of`]).
//! Natively the event's path is the file's own, and the app reads it.

use std::path::PathBuf;

use damascene_core::prelude::{UiEvent, UiEventKind};

/// A file the user handed the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    /// The browser's number for it, until it is uploaded.
    pub id: u64,
    pub name: String,
    pub size: u64,
}

const SCHEME: &str = "pp-file";

impl Picked {
    /// The event `path` that carries this file.
    pub fn path(&self) -> PathBuf {
        PathBuf::from(format!("{SCHEME}/{}/{}/{}", self.id, self.size, self.name))
    }

    /// The file a `FileDropped` event carries, if it is one.
    pub fn of(event: &UiEvent) -> Option<Picked> {
        if event.kind != UiEventKind::FileDropped {
            return None;
        }
        let path = event.path.as_ref()?.to_str()?;
        let mut parts = path.splitn(4, '/');
        (parts.next()? == SCHEME).then_some(())?;
        let id = parts.next()?.parse().ok()?;
        let size = parts.next()?.parse().ok()?;
        Some(Picked {
            id,
            name: parts.next()?.to_owned(),
            size,
        })
    }

    /// The event a Browse… for `key` brings this file in as: a
    /// `FileDropped` routed to `key`.
    pub fn event_for(&self, key: &str) -> UiEvent {
        let mut event = UiEvent::synthetic_click(key);
        event.kind = UiEventKind::FileDropped;
        event.path = Some(self.path());
        event.click_count = 0;
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_file_rides_its_event_and_comes_back() {
        let file = Picked {
            id: 7,
            name: "7125 - (A) Top.dxf".into(),
            size: 1234,
        };
        assert_eq!(
            Picked::of(&file.event_for("orders:incoming")),
            Some(file.clone())
        );
        assert_eq!(Picked::of(&UiEvent::synthetic_click("x")), None);
    }

    #[test]
    fn a_name_with_slashes_survives() {
        let file = Picked {
            id: 1,
            name: "a/b.dxf".into(),
            size: 0,
        };
        assert_eq!(
            Picked::of(&file.event_for("k")).map(|p| p.name),
            Some("a/b.dxf".into())
        );
    }
}
