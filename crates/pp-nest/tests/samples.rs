//! The beds of the sample projects in `print-packer/examples/`, beside the
//! repository (`docs/design.md` section 2, "Sample files"), filled. A
//! sample that is not there skips its test.

use std::time::Duration;

use pp_model::Project;
use pp_nest::{Ended, Job, Layout, Note, Refused, Request, Turns, Watch, clearance, job, nest, offered};
use pp_shadow::Options;

fn sample(name: &str) -> Option<Project> {
    let path = format!("{}/../../../examples/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read(&path) {
        Ok(bytes) => Some(pp_3mf::read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))),
        Err(_) => {
            eprintln!("skipped: no {path}");
            None
        }
    }
}

fn job_of(project: &Project, bed: usize) -> Job {
    let offer = offered(&project.settings);
    job(project, bed, offer.spacing_mm, offer.margin_mm, Turns::Any, &Options { tolerance_mm: 0.05 }).unwrap_or_else(|refused| panic!("bed {bed}: {refused}"))
}

/// Stops the search once it has as many sets as it is known to find.
struct Enough(usize, usize);

impl Watch for Enough {
    fn found(&mut self, layout: &Layout) {
        self.1 = layout.sets;
    }
    fn stop(&self) -> bool {
        self.1 >= self.0
    }
}

/// Fills a bed until it holds `sets` sets, which the search has been seen
/// to reach in a fraction of a second (`docs/design.md` section 6 has what
/// it reaches in the end). `ended` is how: stopped there, or the bed full.
fn fills(project: &Project, bed: usize, sets: usize, ended: Ended) {
    let job = job_of(project, bed);
    let request = Request { tries: 1, time: Some(Duration::from_secs(60)), ..job.request };
    let mut watch = Enough(sets, 0);
    let outcome = nest(&request, &mut watch).unwrap_or_else(|err| panic!("bed {bed}: {err}"));
    assert_eq!(outcome.layout.sets, sets, "bed {bed} ended {:?}", outcome.ended);
    assert_eq!(outcome.ended, ended, "bed {bed}");
    assert!(outcome.hulled.is_empty(), "bed {bed}: {:?}", outcome.hulled);
    for (item, part) in request.set.iter().enumerate() {
        assert_eq!(outcome.layout.placed.iter().filter(|placed| placed.item == item).count(), sets * part.count, "bed {bed}, item {item}");
    }
    let measured = clearance(&request, &outcome.layout);
    assert!(measured.between_mm >= request.spacing_mm && measured.edge_mm >= request.margin_mm, "bed {bed}: {measured:?}");
}

#[test]
fn a_job_is_its_beds_set_where_it_lies() {
    let Some(project) = sample("oven display mounts.3mf") else { return };
    for bed in 0..4 {
        let job = job_of(&project, bed);
        // Three crosses and a plate, and on the last bed the crosses alone.
        let counts: Vec<usize> = job.request.set.iter().map(|item| item.count).collect();
        assert_eq!(counts, if bed < 3 { vec![3, 1] } else { vec![3] }, "bed {bed}");
        assert_eq!(job.request.bed, ([0.0, 0.0], [360.0, 360.0]));
        assert_eq!((job.request.spacing_mm, job.request.margin_mm), (2.0, 0.0));
        // Two extruders and the tower switched on.
        assert_eq!(job.notes, vec![Note::WipeTower]);
        for (item, instances) in job.request.set.iter().zip(&job.instances) {
            assert_eq!(instances.len(), item.count);
            assert!(instances.iter().all(|&i| project.instances[i].bed == Some(bed)));
            // In the bed's own frame, whichever bed it is.
            assert!(item.outline.iter().all(|p| (0.0..=360.0).contains(&p[0]) && (0.0..=360.0).contains(&p[1])), "bed {bed}: {:?}", item.outline);
        }
        // As the parts lie, the set is a layout of one.
        let as_it_lies = Layout { sets: 1, placed: job.request.set.iter().enumerate().map(|(item, _)| pp_nest::Placed { item, turn_deg: 0.0, move_mm: [0.0, 0.0] }).collect() };
        assert!(clearance(&job.request, &as_it_lies).edge_mm >= 0.0, "bed {bed}");
    }
    assert_eq!(job(&project, 4, 2.0, 0.0, Turns::Any, &Options { tolerance_mm: 0.05 }), Err(Refused::NoSuchBed));
}

#[test]
fn the_oven_mounts_beds_are_filled() {
    let Some(project) = sample("oven display mounts.3mf") else { return };
    // Two plates fill a bed's width, and a third has no room.
    fills(&project, 0, 2, Ended::Stopped);
    fills(&project, 3, 6, Ended::Stopped);
}

#[test]
fn the_paper_slicers_bed_is_filled() {
    let Some(project) = sample("paper_slicer_v2d_body.3mf") else { return };
    fills(&project, 0, 10, Ended::Stopped);
}

#[test]
fn bambu_studios_plates_are_filled() {
    let Some(project) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    // One extruder: no tower to warn of.
    assert!(job_of(&project, 0).notes.is_empty());
    // Four bodies and four covers are half the plate: no second set has
    // the area.
    fills(&project, 0, 1, Ended::Full);
    fills(&project, 1, 5, Ended::Stopped);
}

#[test]
fn a_search_stops_when_its_time_is_up() {
    let Some(project) = sample("paper_slicer_v2d_body.3mf") else { return };
    // Two seconds end in the middle of fitting the 13th set, which takes
    // some seconds. Stopped only between the engine's own bouts, as it was
    // at first, such a search ran 9 s over a limit of 1.5 s.
    let request = Request { time: Some(Duration::from_secs(2)), ..job_of(&project, 0).request };
    let started = std::time::Instant::now();
    let outcome = nest(&request, &mut pp_nest::Unwatched).unwrap();
    assert_eq!(outcome.ended, Ended::OutOfTime);
    assert!(outcome.layout.sets >= 10, "{} sets", outcome.layout.sets);
    assert!(started.elapsed() < Duration::from_millis(2500), "{:?}", started.elapsed());
}

/// The least and greatest corners of some points.
fn corners(points: &[pp_model::Point]) -> [f64; 4] {
    let fold = |axis: usize, least: bool| points.iter().map(|p| p[axis]).fold(if least { f64::MAX } else { f64::MIN }, if least { f64::min } else { f64::max });
    [fold(0, true), fold(1, true), fold(0, false), fold(1, false)]
}

/// Every copy a layout stands for casts the shadow the layout placed: the
/// part's outline, turned and moved, on the bed it was for.
fn replicas_lie_as_placed(project: &Project, bed: usize, sets: usize) {
    let job = job_of(project, bed);
    let request = Request { tries: 1, time: Some(Duration::from_secs(60)), ..job.request.clone() };
    let outcome = nest(&request, &mut Enough(sets, 0)).unwrap();
    assert_eq!(outcome.layout.sets, sets);
    let replicas = job.replicas(project, &outcome.layout);
    assert_eq!(replicas.len(), outcome.layout.placed.len());
    let origin = project.beds[bed].origin;
    for (replica, placed) in replicas.iter().zip(&outcome.layout.placed) {
        // A copy of one of the bed's instances of the placed part.
        assert!(job.instances[placed.item].contains(&replica.of));
        let source = &project.instances[replica.of];
        assert_eq!(replica.transform.translation[2], source.transform.translation[2]);
        let copy = pp_model::Instance { transform: replica.transform, ..source.clone() };
        let cast = pp_shadow::shadow(&copy, &project.meshes, &Options { tolerance_mm: 0.05 }).unwrap();
        let meant: Vec<pp_model::Point> = request.set[placed.item].outline.iter().map(|&p| placed.apply(p)).map(|p| [p[0] + origin[0], p[1] + origin[1]]).collect();
        // Each is an outline within 0.05 mm of the same shadow, reduced
        // on its own.
        let (lies, placed_at) = (corners(&cast.outline), corners(&meant));
        assert!(lies.iter().zip(&placed_at).all(|(a, b)| (a - b).abs() < 0.11), "bed {bed}: a copy of {} lies at {lies:?}, and was placed at {placed_at:?}", replica.of);
        let (cast, meant) = (pp_shadow::area(&cast.outline), pp_shadow::area(&meant));
        assert!((cast - meant).abs() < 0.005 * meant, "bed {bed}: {cast} mm2 for {meant}");
    }
    // Every one of the bed's instances is copied once for each set.
    for &source in job.instances.iter().flatten() {
        assert_eq!(replicas.iter().filter(|replica| replica.of == source).count(), sets, "bed {bed}, instance {source}");
    }
}

#[test]
fn the_copies_a_layout_stands_for_lie_where_it_put_them() {
    // Beds that are not at the world's origin, and parts that are turned
    // as they lie.
    if let Some(project) = sample("oven display mounts.3mf") {
        replicas_lie_as_placed(&project, 1, 2);
        replicas_lie_as_placed(&project, 3, 4);
    }
    if let Some(project) = sample("paper_slicer_v2d_body_bambu.3mf") {
        replicas_lie_as_placed(&project, 1, 3);
    }
}

#[test]
fn a_bed_as_it_lies_is_a_layout_of_one_set() {
    // Instances turned to one another (Bambu Studio's plate 1 has four
    // bodies and four covers, each lying its own way) and beds away from
    // the world's origin.
    for (name, bed) in [("paper_slicer_v2d_body_bambu.3mf", 0), ("oven display mounts.3mf", 3)] {
        let Some(project) = sample(name) else { continue };
        let job = job_of(&project, bed);
        let lies = job.lies(&project);
        assert_eq!(lies.sets, 1);
        let origin = project.beds[bed].origin;
        let mut at = 0;
        for (item, instances) in job.instances.iter().enumerate() {
            for &instance in instances {
                let placed = lies.placed[at];
                at += 1;
                assert_eq!(placed.item, item);
                let cast = pp_shadow::shadow(&project.instances[instance], &project.meshes, &Options { tolerance_mm: 0.05 }).unwrap();
                let own: Vec<pp_model::Point> = cast.outline.iter().map(|p| [p[0] - origin[0], p[1] - origin[1]]).collect();
                let said: Vec<pp_model::Point> = job.request.set[item].outline.iter().map(|&p| placed.apply(p)).collect();
                let (own, said) = (corners(&own), corners(&said));
                assert!(own.iter().zip(&said).all(|(a, b)| (a - b).abs() < 0.11), "{name}, instance {instance}: lies at {own:?}, said to lie at {said:?}");
            }
        }
        assert_eq!(at, lies.placed.len());
    }
}
