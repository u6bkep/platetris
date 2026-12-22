//! The shadows of the sample projects in `print-packer/examples/`, beside
//! the repository (`docs/design.md` section 2, "Sample files"). A sample
//! that is not there skips its test.

use std::time::{Duration, Instant};

use pp_model::{Point, Project};
use pp_shadow::{Options, area, boundaries, contains, shadow};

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

/// How far `p` is from the nearest edge of `polygon`.
fn off_boundary(p: Point, polygon: &[Point]) -> f64 {
    (0..polygon.len())
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            let along = [b[0] - a[0], b[1] - a[1]];
            let t = (((p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1]) / (along[0] * along[0] + along[1] * along[1])).clamp(0.0, 1.0);
            (p[0] - a[0] - t * along[0]).hypot(p[1] - a[1] - t * along[1])
        })
        .fold(f64::MAX, f64::min)
}

fn extent(points: &[Point]) -> Point {
    [0, 1].map(|i| points.iter().map(|p| p[i]).fold(f64::MIN, f64::max) - points.iter().map(|p| p[i]).fold(f64::MAX, f64::min))
}

/// Each part's true shadow: its area, and its extent across and along.
fn measured(project: &Project) -> Vec<(f64, Point)> {
    project
        .parts()
        .iter()
        .map(|part| {
            let pieces = boundaries(&project.instances[part.instances[0]], &project.meshes);
            assert_eq!(pieces.len(), 1, "each sample part is in one piece");
            (area(&pieces[0]), extent(&pieces[0]))
        })
        .collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn the_oven_mounts() {
    let Some(project) = sample("oven display mounts.3mf") else { return };
    let parts = measured(&project);
    // A cross of two rounded bars, and a rounded rectangle.
    assert!(near(parts[0].0, 2182.1) && near(parts[1].0, 33510.8), "{parts:?}");
    assert!(near(parts[0].1[0], 112.0) && near(parts[0].1[1], 87.0), "{parts:?}");
    assert!(near(parts[1].1[0], 165.1) && near(parts[1].1[1], 203.2), "{parts:?}");
}

#[test]
fn one_mesh_casts_one_shadow_whichever_slicer_saved_it() {
    let (Some(prusa), Some(bambu)) = (sample("paper_slicer_v2d_body.3mf"), sample("paper_slicer_v2d_body_bambu.3mf")) else { return };
    let (prusa, bambu) = (measured(&prusa), measured(&bambu));
    for (p, b) in prusa.iter().zip(&bambu) {
        assert!(near(p.0, b.0), "{p:?} and {b:?}");
    }
    assert!(near(prusa[0].0, 6167.2) && near(prusa[1].0, 1611.3), "{prusa:?}");
    // The body lies a quarter turn round in Bambu Studio's project. Its
    // shadow is no smaller than the box Bambu Studio recorded for its
    // first layer (68.98 by 110.69, in `Metadata/plate_1.json`).
    assert!(near(prusa[0].1[0], bambu[0].1[1]) && near(prusa[0].1[1], bambu[0].1[0]));
    assert!(bambu[0].1[0] >= 68.98 && bambu[0].1[1] >= 110.69, "{bambu:?}");
}

/// Every instance of every sample, at each tolerance: the outline is
/// nowhere inside the true shadow, nowhere more than the tolerance outside
/// it, and has no more points.
#[test]
fn an_outline_is_never_inside_its_shadow() {
    const NEAR: f64 = 1e-6;
    for name in ["oven display mounts.3mf", "paper_slicer_v2d_body.3mf", "paper_slicer_v2d_body_bambu.3mf"] {
        let Some(project) = sample(name) else { continue };
        for (i, instance) in project.instances.iter().enumerate() {
            let exact = boundaries(instance, &project.meshes).remove(0);
            for tolerance in [0.01, 0.05, 0.2] {
                let simple = shadow(instance, &project.meshes, &Options { tolerance_mm: tolerance }).expect("a shadow");
                let what = format!("{name}, instance {i}, at {tolerance}");
                assert_eq!(simple.pieces, 1, "{what}");
                assert!(simple.outline.len() <= exact.len(), "{what}");
                assert!(area(&simple.outline) >= area(&exact) - NEAR, "{what}: smaller");
                for &p in &exact {
                    assert!(contains(&simple.outline, p) || off_boundary(p, &simple.outline) < NEAR, "{what}: {p:?} of the shadow is outside the outline");
                }
                for &p in &simple.outline {
                    assert!(off_boundary(p, &exact) <= tolerance + NEAR, "{what}: {p:?} is {} outside", off_boundary(p, &exact));
                }
            }
        }
    }
}

/// The paper slicer's body, 100,938 triangles, took 14 s before the union
/// was given a fine enough grid (`pp_shadow::Grid`); it takes about 20 ms
/// optimised. The limit is far above what an unoptimised build needs.
#[test]
fn a_large_mesh_is_quick() {
    let Some(project) = sample("paper_slicer_v2d_body.3mf") else { return };
    let start = Instant::now();
    let found = shadow(&project.instances[0], &project.meshes, &Options { tolerance_mm: 0.05 }).expect("a shadow");
    let took = start.elapsed();
    eprintln!("{} points in {took:.0?}", found.outline.len());
    assert!(took < Duration::from_secs(3), "took {took:.0?}");
}
