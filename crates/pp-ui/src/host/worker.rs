//! The search in a browser (`docs/design.md` section 8): a worker that
//! loads the page's own wasm and runs one search.
//!
//! The worker's script (`web/worker.js`) loads the wasm, says it is ready,
//! and gives each message it is sent to [`run_in_worker`]: a request, as
//! numbers (`search::encode_request`). What the search says comes back the
//! same way. A worker that is searching hears nothing until it is done, so
//! a search is stopped by ending its worker, and each search has a worker
//! of its own.

use std::cell::RefCell;
use std::rc::Rc;

use pp_nest::Request;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use super::WebHandle;
use crate::search::{Searcher, Told, decode_request, decode_told, encode_request, encode_told};

/// The search in workers of the page. `script` is the worker's script, as
/// the page names it.
pub struct Worked {
    script: String,
    said: Rc<RefCell<Vec<Told>>>,
    /// The handle that brings a frame, once the host has started.
    wake: Rc<RefCell<Option<WebHandle>>>,
    /// The worker searching, with what it listens with, kept while it
    /// lives.
    running: Option<(web_sys::Worker, Closure<dyn FnMut(web_sys::MessageEvent)>)>,
}

impl Worked {
    pub fn new(script: String) -> (Self, Rc<RefCell<Option<WebHandle>>>) {
        let wake = Rc::new(RefCell::new(None));
        (Self { script, said: Rc::default(), wake: wake.clone(), running: None }, wake)
    }
}

impl Searcher for Worked {
    fn start(&mut self, run: u64, request: Request) {
        self.stop();
        let options = web_sys::WorkerOptions::new();
        options.set_type(web_sys::WorkerType::Module);
        let worker = match web_sys::Worker::new_with_options(&self.script, &options) {
            Ok(worker) => worker,
            Err(e) => {
                self.said.borrow_mut().push(Told::Ended { run, outcome: Err(format!("the page could not start a worker to search in: {e:?}")) });
                return;
            }
        };
        let numbers = js_sys::Float64Array::from(encode_request(run, &request).as_slice());
        let (said, wake, to) = (self.said.clone(), self.wake.clone(), worker.clone());
        let heard = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let data = event.data();
            // The worker has loaded the wasm: it is given its search.
            if data.as_string().as_deref() == Some("ready") {
                let _ = to.post_message(&numbers);
                return;
            }
            let parts = js_sys::Array::from(&data);
            let numbers = parts.get(0).dyn_into::<js_sys::Float64Array>().map(|numbers| numbers.to_vec()).unwrap_or_default();
            if let Some(told) = decode_told(&numbers, parts.get(1).as_string()) {
                said.borrow_mut().push(told);
                if let Some(handle) = wake.borrow().as_ref() {
                    handle.request_redraw();
                }
            }
        });
        worker.set_onmessage(Some(heard.as_ref().unchecked_ref()));
        self.running = Some((worker, heard));
    }

    fn stop(&mut self) {
        if let Some((worker, _)) = self.running.take() {
            worker.terminate();
        }
        self.said.borrow_mut().clear();
    }

    fn take(&mut self) -> Vec<Told> {
        let said = std::mem::take(&mut *self.said.borrow_mut());
        // A search that has ended has no more use for its worker.
        if said.iter().any(|told| matches!(told, Told::Ended { .. }))
            && let Some((worker, _)) = self.running.take()
        {
            worker.terminate();
        }
        said
    }
}

/// In the worker: runs the search a message asks for, posting what it
/// finds to the page.
#[wasm_bindgen]
pub fn run_in_worker(request: js_sys::Float64Array) {
    let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let post = |told: Told| {
        let (numbers, why) = encode_told(&told);
        let message = js_sys::Array::of2(&js_sys::Float64Array::from(numbers.as_slice()), &why.map_or(JsValue::NULL, JsValue::from));
        let _ = scope.post_message(&message);
    };
    match decode_request(&request.to_vec()) {
        Some((run, request)) => crate::search::run(run, &request, post, || false),
        None => post(Told::Ended { run: 0, outcome: Err("the worker was sent what is no request".into()) }),
    }
}
