// Copied from fabric-cutting (crates/fc-ui/src/host/files.rs at ba38392).
// Changed: a file is read into memory rather than uploaded, and a download
// is made from bytes rather than fetched from a server.

//! Files dropped on the canvas or chosen with Browse… (damascene's own
//! browser host has no file drop, so this copy of it does).
//!
//! The browser's `File`s stay here, each under a number ([`keep`],
//! [`take`]); the app gets a [`Picked`] for each, as a `FileDropped` event:
//! a drop is routed through damascene's own `file_dropped`, so it goes to
//! the keyed element under the pointer (a slot chip, an order row,
//! Incoming), and a dragged file over the page goes through
//! `file_hovered`, so drop targets can light up. A Browse… brings its files
//! to the element that asked. The app asks for a file's bytes by its
//! number ([`read`]).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::files::Picked;

/// What the page's listeners caught, for the next frame.
pub(super) enum Caught {
    /// Files dragged over the page, at a point of the canvas.
    Hover(f32, f32),
    /// The drag left the page, or was given up.
    HoverEnded,
    /// Files dropped at a point of the canvas.
    Drop(f32, f32, Vec<Picked>),
    /// Files chosen with Browse…, for the element keyed so.
    Chosen(String, Vec<Picked>),
}

thread_local! {
    static FILES: RefCell<(u64, HashMap<u64, web_sys::File>)> = RefCell::new((0, HashMap::new()));
    static CAUGHT: RefCell<VecDeque<Caught>> = const { RefCell::new(VecDeque::new()) };
}

/// Keeps a browser file and gives its [`Picked`].
fn keep(file: web_sys::File) -> Picked {
    FILES.with(|f| {
        let (next, kept) = &mut *f.borrow_mut();
        *next += 1;
        let picked = Picked {
            id: *next,
            name: file.name(),
            size: file.size() as u64,
        };
        kept.insert(*next, file);
        picked
    })
}

/// The browser file numbered `id`, taken out (once uploaded, it is not
/// needed again).
pub(crate) fn take(id: u64) -> Option<web_sys::File> {
    FILES.with(|f| f.borrow_mut().1.remove(&id))
}

/// What the listeners caught since the last frame.
pub(super) fn caught() -> Vec<Caught> {
    CAUGHT.with(|c| c.borrow_mut().drain(..).collect())
}

fn files_of(list: Option<web_sys::FileList>) -> Vec<Picked> {
    let Some(list) = list else { return Vec::new() };
    (0..list.length())
        .filter_map(|i| list.get(i))
        .map(keep)
        .collect()
}

/// Listens for files dragged over and dropped on the canvas; `wake` brings
/// the frame that hands them to the app.
pub(super) fn listen(canvas: &web_sys::HtmlCanvasElement, wake: impl Fn() + Clone + 'static) {
    let catch = move |caught: Caught, wake: &dyn Fn()| {
        CAUGHT.with(|c| c.borrow_mut().push_back(caught));
        wake();
    };
    let over = {
        let wake = wake.clone();
        Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |e: web_sys::DragEvent| {
            // Cancelling dragover is what lets the drop happen here.
            e.prevent_default();
            if let Some(dt) = e.data_transfer() {
                dt.set_drop_effect("copy");
            }
            catch(
                Caught::Hover(e.offset_x() as f32, e.offset_y() as f32),
                &wake,
            );
        })
    };
    let left = {
        let wake = wake.clone();
        Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |_e: web_sys::DragEvent| {
            catch(Caught::HoverEnded, &wake)
        })
    };
    let drop = Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |e: web_sys::DragEvent| {
        // The browser would otherwise open the file in place of the page.
        e.prevent_default();
        let files = files_of(e.data_transfer().and_then(|dt| dt.files()));
        catch(
            Caught::Drop(e.offset_x() as f32, e.offset_y() as f32, files),
            &wake,
        );
    });
    for (kind, f) in [
        ("dragenter", &over),
        ("dragover", &over),
        ("dragleave", &left),
        ("drop", &drop),
    ] {
        let _ = canvas.add_event_listener_with_callback(kind, f.as_ref().unchecked_ref());
    }
    // The page's listeners live as long as the page.
    over.forget();
    left.forget();
    drop.forget();
}

/// Opens the browser's file chooser (one 3MF project) for the
/// element keyed `key`; what is chosen comes back as [`Caught::Chosen`].
/// Called within the frame that follows the user's press, which the browser
/// still counts as the user's doing.
pub(super) fn browse(key: String, wake: impl Fn() + 'static) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(input) = document.create_element("input") else {
        return;
    };
    let Ok(input) = input.dyn_into::<web_sys::HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(".3mf,.3MF");
    let chosen = {
        let input = input.clone();
        Closure::once(move |_e: web_sys::Event| {
            let files = files_of(input.files());
            if !files.is_empty() {
                CAUGHT.with(|c| c.borrow_mut().push_back(Caught::Chosen(key, files)));
                wake();
            }
        })
    };
    input.set_onchange(Some(chosen.as_ref().unchecked_ref()));
    chosen.forget();
    input.click();
}

/// Saves `blob` as a download named `name`: an answer the app fetched
/// itself (a POST's), which a link cannot.
pub(crate) fn save(blob: &web_sys::Blob, name: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(blob) else {
        return;
    };
    if let Ok(a) = document.create_element("a")
        && let Ok(a) = a.dyn_into::<web_sys::HtmlAnchorElement>()
    {
        a.set_href(&url);
        a.set_download(name);
        a.click();
    }
    // The browser has the file by the time this runs.
    let revoke = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    if let Some(window) = web_sys::window() {
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000);
    }
}

/// Saves `bytes` as a download named `name`.
pub(crate) fn download(name: &str, bytes: &[u8]) {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type("model/3mf");
    if let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag) {
        save(&blob, name);
    }
}

/// Reads the browser file numbered `id` into memory and gives its bytes,
/// or why it could not be read, to `done`. The file is taken out: it is
/// read once.
pub(crate) fn read(id: u64, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
    let Some(file) = take(id) else {
        done(Err("the file is no longer with the page".into()));
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let read = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        done(match read {
            Ok(buffer) => Ok(js_sys::Uint8Array::new(&buffer).to_vec()),
            Err(e) => Err(format!("{e:?}")),
        });
    });
}
