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
