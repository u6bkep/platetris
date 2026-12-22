//! The search behind one interface (`docs/design.md` section 8): started
//! and stopped by the app, which is told of each larger layout as it is
//! found and of how the search ended.
//!
//! Natively it is a thread ([`Threaded`]). In a browser it is a worker
//! that loads the same wasm (`host/worker.rs`), is sent the request as
//! numbers ([`encode_request`]) and posts what it finds as numbers
//! ([`encode_told`]); the worker is busy while it searches and cannot be
//! told to stop, so stopping ends it.

use std::time::Duration;

use pt_nest::{Clearance, Ended, Item, Layout, Outcome, Placed, Request, Turns};

/// What a search says. `run` is the number its start was given: what a
/// search that has been stopped still says is known by it, and dropped.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// A layout of more sets than any before it.
    Found { run: u64, layout: Layout },
    /// The search is over: how it ended, or why it could not be made.
    Ended { run: u64, outcome: Result<Ended, String> },
}

impl Told {
    pub fn run(&self) -> u64 {
        match self {
            Told::Found { run, .. } | Told::Ended { run, .. } => *run,
        }
    }
}

/// A search that can be started and stopped. One runs at a time: starting
/// another stops the one running.
pub trait Searcher {
    fn start(&mut self, run: u64, request: Request);
    /// Stops the search running, if one is. It says no more, not even that
    /// it ended.
    fn stop(&mut self);
    /// What has been said since this was last asked, oldest first.
    fn take(&mut self) -> Vec<Told>;
}

/// Tells of each layout as the search finds it, and stops when asked.
struct Teller<F: FnMut(Told), S: Fn() -> bool> {
    run: u64,
    tell: F,
    stopped: S,
}

impl<F: FnMut(Told), S: Fn() -> bool> pt_nest::Watch for Teller<F, S> {
    fn found(&mut self, layout: &Layout) {
        (self.tell)(Told::Found { run: self.run, layout: layout.clone() });
    }
    fn stop(&self) -> bool {
        (self.stopped)()
    }
}

/// Runs a search to its end where it is called, telling `tell` of each
/// layout and then of the end. `stopped` is asked whether to stop early.
pub fn run(run: u64, request: &Request, mut tell: impl FnMut(Told), stopped: impl Fn() -> bool) {
    let outcome = pt_nest::nest(request, &mut Teller { run, tell: &mut tell, stopped });
    tell(Told::Ended { run, outcome: outcome.map(|outcome: Outcome| outcome.ended).map_err(|e| e.to_string()) });
}

#[cfg(not(target_arch = "wasm32"))]
pub use threaded::Threaded;

#[cfg(not(target_arch = "wasm32"))]
mod threaded {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};

    use super::*;

    /// The search on a thread of its own.
    pub struct Threaded {
        said: Receiver<Told>,
        say: Sender<Told>,
        /// The running search's flag to stop, and its number.
        running: Option<(Arc<AtomicBool>, u64)>,
        /// Called from the search's thread whenever it has said something,
        /// to bring the frame that hears it.
        wake: Arc<dyn Fn() + Send + Sync>,
    }

    impl Threaded {
        pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
            let (say, said) = channel();
            Self { said, say, running: None, wake: Arc::new(wake) }
        }
    }

    impl Searcher for Threaded {
        fn start(&mut self, run: u64, request: Request) {
            self.stop();
            let stop = Arc::new(AtomicBool::new(false));
            self.running = Some((stop.clone(), run));
            let (say, wake) = (self.say.clone(), self.wake.clone());
            std::thread::spawn(move || {
                super::run(
                    run,
                    &request,
                    |told| {
                        // A search that was stopped says nothing more.
                        if !stop.load(Ordering::Relaxed) {
                            let _ = say.send(told);
                            wake();
                        }
                    },
                    || stop.load(Ordering::Relaxed),
                );
            });
        }

        fn stop(&mut self) {
            if let Some((stop, _)) = self.running.take() {
                stop.store(true, Ordering::Relaxed);
            }
        }

        fn take(&mut self) -> Vec<Told> {
            let now = self.running.as_ref().map(|(_, run)| *run);
            let said: Vec<Told> = self.said.try_iter().filter(|told| Some(told.run()) == now).collect();
            if said.iter().any(|told| matches!(told, Told::Ended { .. })) {
                self.running = None;
            }
            said
        }
    }
}

// What follows is how a request and what is told cross between the page
// and its worker: as numbers, which a message carries without being
// copied twice, and with the search's error, if any, as text beside them.

fn ended_code(ended: &Ended) -> [f64; 3] {
    match ended {
        Ended::Full => [0.0, 0.0, 0.0],
        Ended::NoRoomFound => [1.0, 0.0, 0.0],
        Ended::OutOfTime => [2.0, 0.0, 0.0],
        Ended::Stopped => [3.0, 0.0, 0.0],
        Ended::TooMany => [4.0, 0.0, 0.0],
        Ended::Fault(measured) => [5.0, measured.between_mm, measured.edge_mm],
    }
}

fn ended_of(code: &[f64]) -> Option<Ended> {
    Some(match *code.first()? as i64 {
        0 => Ended::Full,
        1 => Ended::NoRoomFound,
        2 => Ended::OutOfTime,
        3 => Ended::Stopped,
        4 => Ended::TooMany,
        5 => Ended::Fault(Clearance { between_mm: *code.get(1)?, edge_mm: *code.get(2)? }),
        _ => return None,
    })
}

/// A request as numbers.
pub fn encode_request(run: u64, request: &Request) -> Vec<f64> {
    let turns = match request.turns {
        Turns::Any => 0.0,
        Turns::Quarter => 1.0,
        Turns::AsPlaced => 2.0,
    };
    let (low, high) = request.bed;
    let mut out = vec![run as f64, low[0], low[1], high[0], high[1], request.spacing_mm, request.margin_mm, turns, request.seed as f64, request.tries as f64, request.time.map_or(-1.0, |time| time.as_secs_f64()), request.set.len() as f64];
    for item in &request.set {
        out.push(item.count as f64);
        out.push(item.outline.len() as f64);
        out.extend(item.outline.iter().flatten());
    }
    out
}

/// The request [`encode_request`] wrote, and its run; `None` for numbers
/// it did not write.
pub fn decode_request(numbers: &[f64]) -> Option<(u64, Request)> {
    let mut rest = numbers.iter().copied();
    let mut next = || rest.next();
    let run = next()? as u64;
    let bed = ([next()?, next()?], [next()?, next()?]);
    let (spacing_mm, margin_mm) = (next()?, next()?);
    let turns = match next()? as i64 {
        0 => Turns::Any,
        1 => Turns::Quarter,
        2 => Turns::AsPlaced,
        _ => return None,
    };
    let (seed, tries) = (next()? as u64, next()? as usize);
    let time = Some(next()?).filter(|seconds| *seconds >= 0.0).and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    let mut set = Vec::new();
    for _ in 0..next()? as usize {
        let count = next()? as usize;
        let points = next()? as usize;
        let mut outline = Vec::new();
        for _ in 0..points {
            outline.push([next()?, next()?]);
        }
        set.push(Item { outline, count });
    }
    Some((run, Request { bed, set, spacing_mm, margin_mm, turns, seed, tries, time }))
}

/// What a search said, as numbers and, when it could not be made, why.
pub fn encode_told(told: &Told) -> (Vec<f64>, Option<String>) {
    match told {
        Told::Found { run, layout } => {
            let mut out = vec![*run as f64, 0.0, layout.sets as f64];
            for placed in &layout.placed {
                out.extend([placed.item as f64, placed.turn_deg, placed.move_mm[0], placed.move_mm[1]]);
            }
            (out, None)
        }
        Told::Ended { run, outcome: Ok(ended) } => ([&[*run as f64, 1.0][..], &ended_code(ended)].concat(), None),
        Told::Ended { run, outcome: Err(why) } => (vec![*run as f64, 2.0], Some(why.clone())),
    }
}

/// What [`encode_told`] wrote; `None` for anything else.
pub fn decode_told(numbers: &[f64], why: Option<String>) -> Option<Told> {
    let run = *numbers.first()? as u64;
    Some(match *numbers.get(1)? as i64 {
        0 => {
            let placed = numbers[3..].chunks_exact(4).map(|p| Placed { item: p[0] as usize, turn_deg: p[1], move_mm: [p[2], p[3]] }).collect();
            Told::Found { run, layout: Layout { sets: *numbers.get(2)? as usize, placed } }
        }
        1 => Told::Ended { run, outcome: Ok(ended_of(&numbers[2..])?) },
        2 => Told::Ended { run, outcome: Err(why.unwrap_or_default()) },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn squares() -> Request {
        let outline = vec![[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        Request { bed: ([0.0, 0.0], [100.0, 100.0]), set: vec![Item { outline, count: 1 }], spacing_mm: 2.0, margin_mm: 0.5, turns: Turns::Quarter, seed: 7, tries: 1, time: None }
    }

    #[test]
    fn a_request_crosses_as_numbers_and_comes_back() {
        let mut request = squares();
        assert_eq!(decode_request(&encode_request(41, &request)), Some((41, request.clone())));
        request.time = Some(Duration::from_millis(2500));
        request.turns = Turns::Any;
        request.set.push(Item { outline: vec![[1.5, -2.0], [9.0, 0.25], [3.0, 8.0]], count: 4 });
        assert_eq!(decode_request(&encode_request(u64::from(u32::MAX), &request)), Some((u64::from(u32::MAX), request)));
        assert_eq!(decode_request(&[1.0, 2.0]), None);
    }

    #[test]
    fn what_is_told_crosses_as_numbers_and_comes_back() {
        let layout = Layout { sets: 2, placed: vec![Placed { item: 0, turn_deg: 90.0, move_mm: [1.5, 2.5] }, Placed { item: 1, turn_deg: 0.0, move_mm: [-3.0, 40.0] }] };
        let all = [
            Told::Found { run: 3, layout },
            Told::Ended { run: 3, outcome: Ok(Ended::NoRoomFound) },
            Told::Ended { run: 4, outcome: Ok(Ended::Fault(Clearance { between_mm: 1.5, edge_mm: -0.25 })) },
            Told::Ended { run: 5, outcome: Err("the bed is no bed".into()) },
        ];
        for told in all {
            let (numbers, why) = encode_told(&told);
            assert_eq!(decode_told(&numbers, why), Some(told));
        }
        for ended in [Ended::Full, Ended::OutOfTime, Ended::Stopped, Ended::TooMany] {
            let (numbers, why) = encode_told(&Told::Ended { run: 1, outcome: Ok(ended) });
            assert_eq!(decode_told(&numbers, why), Some(Told::Ended { run: 1, outcome: Ok(ended) }));
        }
    }

    /// Waits for a search on a thread to say that it ended, and gives all
    /// it said.
    #[cfg(not(target_arch = "wasm32"))]
    fn heard(search: &mut Threaded) -> Vec<Told> {
        let mut all = Vec::new();
        for _ in 0..3000 {
            all.extend(search.take());
            if all.iter().any(|told| matches!(told, Told::Ended { .. })) {
                return all;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the search did not end: {all:?}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_search_on_a_thread_tells_each_layout_and_then_its_end() {
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woken.clone();
        let mut search = Threaded::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        search.start(1, squares());
        let all = heard(&mut search);
        let found: Vec<usize> = all.iter().filter_map(|told| if let Told::Found { layout, .. } = told { Some(layout.sets) } else { None }).collect();
        assert_eq!(found, (1..=9).collect::<Vec<_>>());
        assert_eq!(all.last(), Some(&Told::Ended { run: 1, outcome: Ok(Ended::Full) }));
        assert_eq!(woken.load(std::sync::atomic::Ordering::Relaxed), 10);
        assert!(search.take().is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_search_stopped_says_no_more_and_another_can_start() {
        let mut search = Threaded::new(|| {});
        // One that would run for a long while: many small parts.
        let many = Request { set: vec![Item { outline: vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]], count: 1 }], ..squares() };
        search.start(1, many.clone());
        std::thread::sleep(Duration::from_millis(50));
        search.stop();
        std::thread::sleep(Duration::from_millis(50));
        assert!(search.take().is_empty());
        // What the first still had to say is not the second's.
        search.start(2, squares());
        let all = heard(&mut search);
        assert!(all.iter().all(|told| told.run() == 2));
        assert_eq!(all.last(), Some(&Told::Ended { run: 2, outcome: Ok(Ended::Full) }));
        // Starting over one that runs stops it.
        search.start(3, many);
        search.start(4, squares());
        assert!(heard(&mut search).iter().all(|told| told.run() == 4));
    }
}
