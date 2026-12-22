//! The search, on beds and parts small enough to know the answer.

use std::time::Duration;

use pp_model::Point;
use pp_nest::{Ended, Item, Layout, Request, Turns, Unwatched, Watch, clearance, nest};

fn rectangle(width: f64, depth: f64) -> Vec<Point> {
    vec![[0.0, 0.0], [width, 0.0], [width, depth], [0.0, depth]]
}

fn request(bed: [f64; 2], set: Vec<Item>) -> Request {
    Request { bed: ([0.0, 0.0], bed), set, spacing_mm: 2.0, margin_mm: 0.0, turns: Turns::Quarter, seed: 1, tries: 2, time: None }
}

fn counts(request: &Request, layout: &Layout) -> Vec<usize> {
    (0..request.set.len()).map(|item| layout.placed.iter().filter(|placed| placed.item == item).count()).collect()
}

#[test]
fn squares_fill_a_bed_to_the_last_that_fits() {
    // Three across need 94 mm of the 100, and four 126.
    let request = request([100.0, 100.0], vec![Item { outline: rectangle(30.0, 30.0), count: 1 }]);
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!(outcome.layout.sets, 9);
    assert_eq!(outcome.layout.placed.len(), 9);
    assert_eq!(outcome.ended, Ended::NoRoomFound);
    assert!(clearance(&request, &outcome.layout).keeps(&request));
    assert!(outcome.hulled.is_empty());
}

#[test]
fn a_set_is_kept_whole() {
    // Two small and one large to a set.
    let request = request([120.0, 80.0], vec![Item { outline: rectangle(10.0, 10.0), count: 2 }, Item { outline: rectangle(40.0, 30.0), count: 1 }]);
    let outcome = nest(&request, &mut Unwatched).unwrap();
    let sets = outcome.layout.sets;
    assert!(sets >= 4, "{sets} sets");
    assert_eq!(counts(&request, &outcome.layout), vec![2 * sets, sets]);
    assert!(clearance(&request, &outcome.layout).keeps(&request));
}

#[test]
fn the_margin_and_the_spacing_are_each_kept() {
    for (spacing_mm, margin_mm) in [(2.0, 5.0), (6.0, 0.0), (0.0, 0.0), (0.0, 3.0)] {
        // A second is enough to come to where the last ones are a squeeze.
        let request = Request { spacing_mm, margin_mm, turns: Turns::Any, tries: 1, time: Some(Duration::from_secs(1)), ..request([90.0, 70.0], vec![Item { outline: vec![[0.0, 0.0], [25.0, 0.0], [0.0, 18.0]], count: 1 }]) };
        let outcome = nest(&request, &mut Unwatched).unwrap();
        let measured = clearance(&request, &outcome.layout);
        assert!(outcome.layout.sets >= 6, "{} sets at {spacing_mm} and {margin_mm}", outcome.layout.sets);
        assert!(measured.between_mm >= spacing_mm && measured.edge_mm >= margin_mm, "{measured:?} at {spacing_mm} and {margin_mm}");
        // And not by far: the engine is asked for little more than is wanted.
        assert!(measured.between_mm < spacing_mm + 0.1 || measured.edge_mm < margin_mm + 0.1, "{measured:?} at {spacing_mm} and {margin_mm}");
    }
}

#[test]
fn a_bed_too_shallow_for_a_part_standing_takes_it_lying() {
    // 50 by 12 on a bed 38 deep: three along and two deep, and only lying.
    let lying = request([200.0, 38.0], vec![Item { outline: rectangle(50.0, 12.0), count: 1 }]);
    let outcome = nest(&Request { turns: Turns::AsPlaced, ..lying.clone() }, &mut Unwatched).unwrap();
    assert_eq!(outcome.layout.sets, 6);
    assert!(outcome.layout.placed.iter().all(|placed| placed.turn_deg == 0.0));

    // Standing, as placed, none fits; by quarter turns they lie down.
    let standing = Request { set: vec![Item { outline: rectangle(12.0, 50.0), count: 1 }], ..lying };
    let outcome = nest(&Request { turns: Turns::AsPlaced, ..standing.clone() }, &mut Unwatched).unwrap();
    assert_eq!((outcome.layout.sets, outcome.ended), (0, Ended::Full));
    let outcome = nest(&standing, &mut Unwatched).unwrap();
    assert_eq!(outcome.layout.sets, 6);
    assert!(outcome.layout.placed.iter().all(|placed| placed.turn_deg == 90.0 || placed.turn_deg == 270.0), "{:?}", outcome.layout.placed);
}

#[test]
fn a_part_larger_than_the_bed_leaves_it_empty() {
    let request = request([50.0, 50.0], vec![Item { outline: rectangle(60.0, 60.0), count: 1 }]);
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!(outcome.layout, Layout::default());
    assert_eq!(outcome.ended, Ended::Full);
}

#[test]
fn a_bed_with_room_for_no_more_by_area_is_full() {
    // Four fit, and a fifth has not the area.
    let request = Request { spacing_mm: 0.0, ..request([100.0, 100.0], vec![Item { outline: rectangle(49.0, 49.0), count: 1 }]) };
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!((outcome.layout.sets, outcome.ended), (4, Ended::Full));
}

#[test]
fn the_same_seed_gives_the_same_layout() {
    let request = Request { turns: Turns::Any, ..request([100.0, 80.0], vec![Item { outline: vec![[0.0, 0.0], [30.0, 0.0], [30.0, 8.0], [8.0, 8.0], [8.0, 25.0], [0.0, 25.0]], count: 1 }]) };
    let first = nest(&request, &mut Unwatched).unwrap();
    assert_eq!(first, nest(&request, &mut Unwatched).unwrap());
    assert!(first.layout.sets >= 8, "{} sets", first.layout.sets);
}

/// Sees every layout, and asks to stop at a count.
struct StopAt {
    sets: usize,
    seen: Vec<usize>,
}

impl Watch for StopAt {
    fn found(&mut self, layout: &Layout) {
        self.seen.push(layout.sets);
    }
    fn stop(&self) -> bool {
        self.seen.last().is_some_and(|&last| last >= self.sets)
    }
}

#[test]
fn every_count_is_reported_and_the_watcher_can_stop_it() {
    let request = request([100.0, 100.0], vec![Item { outline: rectangle(30.0, 30.0), count: 1 }]);
    let mut watch = StopAt { sets: 4, seen: Vec::new() };
    let outcome = nest(&request, &mut watch).unwrap();
    assert_eq!(watch.seen, vec![1, 2, 3, 4]);
    assert_eq!((outcome.layout.sets, outcome.ended), (4, Ended::Stopped));

    let mut watch = StopAt { sets: usize::MAX, seen: Vec::new() };
    nest(&request, &mut watch).unwrap();
    assert_eq!(watch.seen, (1..=9).collect::<Vec<_>>());
}

#[test]
fn with_no_time_nothing_is_found() {
    let request = Request { time: Some(Duration::ZERO), ..request([100.0, 100.0], vec![Item { outline: rectangle(30.0, 30.0), count: 1 }]) };
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!((outcome.layout.sets, outcome.ended), (0, Ended::OutOfTime));
}

#[test]
fn an_outline_that_crosses_itself_is_nested_as_its_hull() {
    // Not what a shadow is, but what the engine refuses.
    let request = request([100.0, 100.0], vec![Item { outline: vec![[0.0, 0.0], [30.0, 30.0], [30.0, 0.0], [0.0, 30.0]], count: 1 }]);
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!(outcome.hulled, vec![0]);
    assert_eq!(outcome.layout.sets, 9);
    assert!(clearance(&request, &outcome.layout).keeps(&request));
}

#[test]
fn a_neck_far_finer_than_the_engines_numbers_is_taken_as_it_is() {
    // Two squares joined at a neck a ten-millionth of a millimetre wide,
    // far from the frame's origin, where 32-bit numbers are 6e-5 mm apart.
    let (neck, far) = (1e-7, 1000.0);
    let outline: Vec<Point> = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0 - neck], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0], [10.0 - neck, 10.0], [0.0, 10.0]].iter().map(|p| [p[0] + far, p[1] + far]).collect();
    let request = request([100.0, 100.0], vec![Item { outline, count: 1 }]);
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert!(outcome.hulled.is_empty());
    assert!(outcome.layout.sets >= 12, "{} sets", outcome.layout.sets);
    assert!(clearance(&request, &outcome.layout).keeps(&request));
}

#[test]
fn the_copies_on_a_bed_are_bounded() {
    // Dots a millimetre across, with room for tens of thousands, in sets
    // of one more than a bed may hold.
    let request = Request { spacing_mm: 0.5, turns: Turns::AsPlaced, ..request([400.0, 400.0], vec![Item { outline: rectangle(1.0, 1.0), count: pp_nest::MOST_COPIES + 1 }]) };
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!((outcome.layout.sets, outcome.ended), (0, Ended::TooMany));
    // Sets of a hundred are laid until the next would be too many: here
    // stopped at three, to keep the test short.
    let request = Request { set: vec![Item { outline: rectangle(1.0, 1.0), count: 100 }], ..request };
    let mut watch = StopAt { sets: 3, seen: Vec::new() };
    let outcome = nest(&request, &mut watch).unwrap();
    assert_eq!((outcome.layout.placed.len(), outcome.ended), (300, Ended::Stopped));
    assert!(clearance(&request, &outcome.layout).keeps(&request));
}

#[test]
fn what_is_no_request_is_refused() {
    let good = request([100.0, 100.0], vec![Item { outline: rectangle(30.0, 30.0), count: 1 }]);
    let refused = |request: Request| nest(&request, &mut Unwatched).is_err();
    assert!(refused(Request { spacing_mm: -1.0, ..good.clone() }));
    assert!(refused(Request { spacing_mm: 1e30, ..good.clone() }));
    assert!(refused(Request { margin_mm: f64::NAN, ..good.clone() }));
    assert!(refused(Request { set: Vec::new(), ..good.clone() }));
    assert!(refused(Request { set: vec![Item { outline: rectangle(30.0, 30.0), count: 0 }], ..good.clone() }));
    assert!(refused(Request { set: vec![Item { outline: vec![[0.0, 0.0], [f64::NAN, 0.0], [5.0, 5.0]], count: 1 }], ..good.clone() }));
    assert!(refused(Request { set: vec![Item { outline: vec![[0.0, 0.0], [1e25, 0.0], [5.0, 5.0]], count: 1 }], ..good.clone() }));
    assert!(refused(Request { set: vec![Item { outline: vec![[0.0, 0.0], [5.0, 5.0]], count: 1 }], ..good.clone() }));
    assert!(refused(Request { bed: ([0.0, 0.0], [f64::INFINITY, 100.0]), ..good.clone() }));
    assert!(refused(Request { bed: ([0.0, 0.0], [f64::NAN, 100.0]), ..good.clone() }));
    // Beds the engine's numbers cannot hold: once these took all the
    // memory there was, or panicked inside the engine.
    assert!(refused(Request { bed: ([0.0, 0.0], [1e30, 1e30]), ..good.clone() }));
    assert!(refused(Request { bed: ([0.0, 0.0], [1e14, 1e14]), ..good.clone() }));
    assert!(refused(Request { bed: ([0.0, 0.0], [100.0, 0.0]), ..good.clone() }));
    assert!(refused(Request { bed: ([100.0, 100.0], [0.0, 0.0]), ..good.clone() }));
    assert!(refused(Request { bed: ([1e9, 0.0], [1e9 + 100.0, 100.0]), ..good }));
}

#[test]
fn a_part_far_longer_than_the_bed_is_not_shown_to_the_engine() {
    let request = Request { turns: Turns::Any, ..request([100.0, 100.0], vec![Item { outline: rectangle(1e5, 1.0), count: 1 }]) };
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert_eq!((outcome.layout.sets, outcome.ended), (0, Ended::Full));
}

#[test]
fn a_time_too_long_to_count_is_no_limit() {
    let request = Request { time: Some(Duration::MAX), ..request([100.0, 100.0], vec![Item { outline: rectangle(30.0, 30.0), count: 1 }]) };
    assert_eq!(nest(&request, &mut Unwatched).unwrap().layout.sets, 9);
}

/// With the engine's own debug assertions on, as a development build
/// would otherwise have them, this search ended in a panic: "coordinate
/// descent exceeded 1000 evals", a check of the engine's that it leaves
/// out of what it ships. Found by a reviewer's search of random requests
/// (2026-12-22); the workspace now builds the engine without them.
#[test]
fn the_engine_runs_as_it_is_shipped() {
    let jagged = [
        [19.95201323267, 110.15035773147],
        [30.45298999218, 95.73079260446],
        [38.61692477413, 84.81135439283],
        [45.80008436005, 78.89225321732],
        [45.03382344116, 75.10469594538],
        [41.63134990829, 63.42613638761],
        [46.13990531651, 55.80976978413],
        [48.39409769664, 31.95489186769],
        [54.66465133571, 25.95758234219],
        [68.86032780475, 40.5509158593],
        [80.39848204963, 39.27714698492],
        [87.7884168322, 50.30293926156],
        [104.25805665091, 54.03846415419],
        [85.92266972116, 70.86486554732],
        [110.05210773663, 72.04234660155],
        [111.09704333553, 86.43750088151],
        [87.88237598917, 91.0957398692],
        [96.47857435177, 102.00021650175],
        [84.42992922112, 104.82673663992],
        [86.29792189697, 131.25531812436],
        [69.11103498664, 107.66630720161],
        [61.01963343637, 106.71829754401],
        [54.5245663457, 108.91138926744],
        [42.35330034388, 118.48814004124],
    ];
    let far = 100000.0;
    let request = Request {
        bed: ([far, far], [far + 217.20117168296, far + 213.27348811939]),
        set: vec![
            Item { outline: jagged.iter().map(|p| [p[0] + far, p[1] + far]).collect(), count: 1 },
            Item { outline: vec![[1486.6450472685497, -578.8841856111228], [1433.019888509852, -578.8841856111228], [1433.019888509852, -527.2611875582023], [1447.292379292353, -527.2611875582023], [1447.292379292353, -564.6116948286219], [1486.6450472685497, -564.6116948286219]], count: 1 },
        ],
        spacing_mm: 2.0,
        margin_mm: 0.0,
        turns: Turns::Any,
        seed: 1327108600494102433,
        tries: 1,
        time: None,
    };
    let outcome = nest(&request, &mut Unwatched).unwrap();
    assert!(outcome.layout.sets >= 4, "{} sets", outcome.layout.sets);
    assert!(clearance(&request, &outcome.layout).keeps(&request));
}

#[test]
fn an_outline_of_thousands_of_points_does_not_hold_the_search_up() {
    // A circle 40 mm across in 3,000 points. Given to the engine as it is,
    // the engine spent over 100 s making its own outline of it, before
    // the search and its time limit had begun.
    let outline = (0..3000).map(|i| (std::f64::consts::TAU * f64::from(i) / 3000.0).sin_cos()).map(|(sin, cos)| [20.0 * cos, 20.0 * sin]).collect();
    let request = Request { turns: Turns::Any, tries: 1, ..request([100.0, 100.0], vec![Item { outline, count: 1 }]) };
    let started = std::time::Instant::now();
    let mut watch = StopAt { sets: 4, seen: Vec::new() };
    let outcome = nest(&request, &mut watch).unwrap();
    assert_eq!(outcome.layout.sets, 4);
    assert!(outcome.hulled.is_empty());
    assert!(clearance(&request, &outcome.layout).keeps(&request));
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
