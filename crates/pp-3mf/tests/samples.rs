//! The sample projects in `print-packer/examples/`, beside the repository
//! (`docs/design.md` section 2, "Sample files"), read and counted. A sample
//! that is not there skips its test.

use pp_3mf::read;
use pp_model::{Project, Slicer};

fn sample(name: &str) -> Option<Project> {
    let path = format!("{}/../../../examples/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read(&path) {
        Ok(bytes) => Some(read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))),
        Err(_) => {
            eprintln!("skipped: no {path}");
            None
        }
    }
}

/// The triangles of each part's first instance, and each bed's set as
/// counts in the order of the parts (0 for a part the bed has none of).
fn counted(project: &Project) -> (Vec<usize>, Vec<Vec<usize>>) {
    let parts = project.parts();
    let triangles = parts
        .iter()
        .map(|part| project.instances[part.instances[0]].printed().map(|v| v.triangles.len()).sum())
        .collect();
    let sets = (0..project.beds.len())
        .map(|bed| {
            let set = project.set(bed, &parts);
            (0..parts.len()).map(|p| set.iter().find(|s| s.0 == p).map_or(0, |s| s.1)).collect()
        })
        .collect();
    (triangles, sets)
}

#[test]
fn prusa_four_beds() {
    let Some(project) = sample("oven display mounts.3mf") else { return };
    assert_eq!(project.slicer, Slicer::Prusa);
    assert!(project.bed.is_rectangle());
    assert_eq!(project.bed.size(), [360.0, 360.0]);
    assert_eq!(project.instances.len(), 15);
    assert_eq!(project.meshes.len(), 2);
    let (triangles, sets) = counted(&project);
    assert_eq!(triangles, vec![3_500, 6_166]);
    assert_eq!(sets, vec![vec![3, 1], vec![3, 1], vec![3, 1], vec![3, 0]]);
    assert_eq!(project.beds.iter().map(|b| b.origin).collect::<Vec<_>>(), vec![[0.0, 0.0], [460.0, 0.0], [0.0, 460.0], [460.0, 460.0]]);
    assert!(project.instances.iter().all(|i| i.bed.is_some() && i.name == "Part 1"));
    assert!(project.beds.iter().all(|b| !b.sequential));
    assert!(project.settings.wipe_tower);
    assert_eq!(project.settings.extruders, 2);
}

#[test]
fn prusa_one_bed() {
    let Some(project) = sample("paper_slicer_v2d_body.3mf") else { return };
    assert_eq!(project.slicer, Slicer::Prusa);
    let (triangles, sets) = counted(&project);
    assert_eq!(triangles, vec![100_938, 70_052]);
    assert_eq!(sets, vec![vec![1, 1]]);
    assert_eq!(project.instances[0].name, "paper_slicer_v2d_body.stl");
    assert_eq!(project.instances[1].name, "paper_slicer_v2c_cover.stl");
}

#[test]
fn bambu_two_plates() {
    let Some(project) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    assert_eq!(project.slicer, Slicer::Bambu);
    assert!(project.bed.is_rectangle());
    assert_eq!(project.bed.size(), [256.0, 256.0]);
    assert_eq!(project.instances.len(), 10);
    // Ten objects, two meshes between them.
    assert_eq!(project.meshes.len(), 2);
    let (triangles, sets) = counted(&project);
    assert_eq!(triangles, vec![100_938, 70_052]);
    // The covers lie at four different turns about Z, and are one part.
    assert_eq!(sets, vec![vec![4, 4], vec![1, 1]]);
    assert_eq!(project.beds[0].origin, [0.0, 0.0]);
    assert!((project.beds[1].origin[0] - 307.2).abs() < 1e-9 && project.beds[1].origin[1] == 0.0);
    assert_eq!(project.settings.brim_type, "auto_brim");
    assert_eq!(project.settings.brim_width_mm, 5.0);
    assert!(project.settings.kept_areas.is_empty());
}

/// Every instance lies within its bed, whichever way the bed was found:
/// PrusaSlicer's by position, Bambu Studio's by what the plate lists.
#[test]
fn instances_lie_on_their_beds() {
    for name in ["oven display mounts.3mf", "paper_slicer_v2d_body.3mf", "paper_slicer_v2d_body_bambu.3mf"] {
        let Some(project) = sample(name) else { continue };
        let (min, max) = project.bed.bounds();
        for (i, instance) in project.instances.iter().enumerate() {
            let bed = &project.beds[instance.bed.unwrap_or_else(|| panic!("{name}: instance {i} is on no bed"))];
            let (low, high) = instance.bounds(&project.meshes).expect("something printed");
            for axis in 0..2 {
                assert!(low[axis] >= min[axis] + bed.origin[axis] - 0.01, "{name}: instance {i} is off its bed's low side");
                assert!(high[axis] <= max[axis] + bed.origin[axis] + 0.01, "{name}: instance {i} is off its bed's high side");
            }
            // And rests on the bed.
            assert!(low[2].abs() < 0.01, "{name}: instance {i} is at height {}", low[2]);
        }
    }
}
