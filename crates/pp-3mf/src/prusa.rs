//! What PrusaSlicer adds to a 3MF (`docs/design.md` section 2,
//! "PrusaSlicer"): its settings, which triangles of an object are which
//! volume, and the beds, which it keeps only as positions.

use std::collections::HashMap;

use pp_model::{Bed, BedShape, Instance, Point, Project, Settings, Slicer, Volume, VolumeKind};

use crate::xml::{self, Node};
use crate::{Archive, Built, Error};

pub(crate) const SETTINGS: &str = "Metadata/Slic3r_PE.config";
pub(crate) const OBJECTS: &str = "Metadata/Slic3r_PE_model.config";

/// The most beds a project has (`MAX_NUMBER_OF_BEDS`).
const MOST_BEDS: usize = 9;

pub(crate) fn project(archive: &mut Archive, built: Built) -> Result<Project, Error> {
    if let Some(by) = built.application.as_deref().filter(|by| before_2_9(by)) {
        return Err(Error::Older { by: by.replacen('-', " ", 1) });
    }
    let settings = settings(&archive.needed(SETTINGS)?);
    let bad = |what: &str| Error::Bad { file: SETTINGS.to_owned(), what: what.to_owned() };
    let outline = settings.get("bed_shape").map(|shape| points(shape)).ok_or_else(|| bad("has no bed_shape"))?;
    let bed = BedShape { outline: outline.filter(|o| o.len() >= 3).ok_or_else(|| bad("has a bed_shape that is not a polygon"))? };

    let objects = match archive.file(OBJECTS)? {
        Some(bytes) => objects(&bytes)?,
        None => HashMap::new(),
    };

    let mut instances = Vec::with_capacity(built.placed.len());
    for placed in &built.placed {
        let mut volumes = Vec::new();
        let mut name = String::new();
        for leaf in &placed.leaves {
            let count = built.meshes[leaf.mesh].triangles.len();
            let whole = || Volume { mesh: leaf.mesh, triangles: 0..count, transform: leaf.transform, kind: VolumeKind::Part };
            match objects.get(&leaf.object).filter(|object| !object.volumes.is_empty()) {
                // No word of the object's volumes: it is all one part.
                None => volumes.push(whole()),
                Some(object) => {
                    if name.is_empty() {
                        name.clone_from(&object.name);
                    }
                    for v in &object.volumes {
                        if v.first > v.last || v.last >= count {
                            return Err(Error::Bad {
                                file: OBJECTS.to_owned(),
                                what: format!("gives object {} a volume of triangles {} to {}, and the object has {count}", leaf.object, v.first, v.last),
                            });
                        }
                        volumes.push(Volume { mesh: leaf.mesh, triangles: v.first..v.last + 1, transform: leaf.transform, kind: v.kind });
                    }
                }
            }
        }
        instances.push(Instance { name, volumes, transform: placed.transform, printable: placed.printable, bed: None });
    }

    let sequential = settings.get("complete_objects").is_some_and(|on| on == "1");
    let beds = assign(&bed, &mut instances, &built.meshes, sequential);
    Ok(Project { slicer: Slicer::Prusa, bed, settings: nesting_settings(&settings), meshes: built.meshes, instances, beds })
}

/// Whether the model's `Application` (`PrusaSlicer-2.8.1`) is a PrusaSlicer
/// from before 2.9.0. Those laid beds out in one row with another gap, and
/// the slicer moves such a project's instances as it loads it
/// (`Plater.cpp`, "Rearranging legacy project"; `m_legacy_layout`). What
/// names no version, or is not PrusaSlicer, is taken as current, as the
/// slicer takes it.
fn before_2_9(application: &str) -> bool {
    let Some(version) = application.strip_prefix("PrusaSlicer-") else { return false };
    let mut numbers = version.split(['.', '-', '+']).map(|n| n.parse::<u32>().ok());
    match (numbers.next().flatten(), numbers.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) < (2, 9),
        _ => false,
    }
}

/// The settings file: `; key = value` lines.
fn settings(bytes: &[u8]) -> HashMap<String, String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let (key, value) = line.strip_prefix(';')?.split_once('=')?;
            Some((key.trim().to_owned(), value.trim().to_owned()))
        })
        .collect()
}

/// `0x0,360x0,360x360,0x360`.
fn points(text: &str) -> Option<Vec<Point>> {
    text.split(',')
        .map(|point| {
            let (x, y) = point.trim().split_once('x')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        })
        .collect()
}

fn nesting_settings(settings: &HashMap<String, String>) -> Settings {
    let text = |key: &str| settings.get(key).map(String::as_str).unwrap_or_default();
    let number = |key: &str| text(key).parse::<f64>().unwrap_or(0.0);
    Settings {
        brim_type: text("brim_type").to_owned(),
        brim_width_mm: number("brim_width"),
        skirt_loops: number("skirts") as u32,
        skirt_distance_mm: number("skirt_distance"),
        wipe_tower: text("wipe_tower") == "1",
        extruders: text("nozzle_diameter").split(',').filter(|d| !d.trim().is_empty()).count(),
        kept_areas: Vec::new(),
    }
}

/// What the slicer says of one object: its name, and its volumes as runs
/// of the object's triangles.
struct ObjectNote {
    name: String,
    volumes: Vec<VolumeNote>,
}

struct VolumeNote {
    first: usize,
    last: usize,
    kind: VolumeKind,
}

/// The slicer's notes on objects, by the id of the object holding the mesh.
fn objects(bytes: &[u8]) -> Result<HashMap<u32, ObjectNote>, Error> {
    let mut notes: HashMap<u32, ObjectNote> = HashMap::new();
    let mut object: Option<u32> = None;
    let mut in_volume = false;
    xml::walk(OBJECTS, bytes, |node| match node {
        Node::Open { name: "object", attributes } => {
            object = attributes.get("id").and_then(|id| id.parse().ok());
            if let Some(id) = object {
                notes.insert(id, ObjectNote { name: String::new(), volumes: Vec::new() });
            }
        }
        Node::Open { name: "volume", attributes } => {
            let run = |key: &str| attributes.get(key).and_then(|n| n.parse::<usize>().ok());
            if let (Some(note), Some(first), Some(last)) = (object.and_then(|id| notes.get_mut(&id)), run("firstid"), run("lastid")) {
                note.volumes.push(VolumeNote { first, last, kind: VolumeKind::Part });
                in_volume = true;
            }
        }
        Node::Open { name: "metadata", attributes } => {
            let Some(note) = object.and_then(|id| notes.get_mut(&id)) else { return };
            let (kind, key, value) = (attributes.get("type"), attributes.get("key"), attributes.get("value"));
            let (Some(kind), Some(key), Some(value)) = (kind, key, value) else { return };
            match (kind.as_str(), key.as_str()) {
                ("object", "name") => note.name.clone_from(value),
                ("volume", "volume_type") if in_volume => {
                    if let Some(volume) = note.volumes.last_mut() {
                        volume.kind = volume_kind(value);
                    }
                }
                // How files from before `volume_type` marked a modifier.
                ("volume", "modifier") if in_volume && value == "1" => {
                    if let Some(volume) = note.volumes.last_mut() {
                        volume.kind = VolumeKind::Modifier;
                    }
                }
                _ => {}
            }
        }
        Node::Close { name: "volume" } => in_volume = false,
        Node::Close { name: "object" } => object = None,
        _ => {}
    })?;
    Ok(notes)
}

/// A kind this tool has not heard of is taken for a part: its shadow then
/// counts, which wastes room at worst.
fn volume_kind(word: &str) -> VolumeKind {
    match word {
        "NegativeVolume" => VolumeKind::Negative,
        "ParameterModifier" => VolumeKind::Modifier,
        "SupportBlocker" => VolumeKind::SupportBlocker,
        "SupportEnforcer" => VolumeKind::SupportEnforcer,
        _ => VolumeKind::Part,
    }
}

/// Where bed `index` is on the grid of beds: a growing square, 0 at its
/// corner (`BedsGrid::index2grid_coords`).
fn cell(index: usize) -> (usize, usize) {
    if index == 0 {
        return (0, 0);
    }
    let id = index + 1;
    let mut a = 1;
    while (a + 1) * (a + 1) < id {
        a += 1;
    }
    let id = id - a * a;
    if id <= a { (a, id - 1) } else { (id - a - 1, a) }
}

/// How far bed `index` is moved from the first (`get_bed_translation`).
fn origin(index: usize, bed: &BedShape) -> Point {
    let size = bed.size();
    let gap = f64::min(100.0, size[0].hypot(size[1]) * 0.3);
    let (x, y) = cell(index);
    [x as f64 * (size[0] + gap), y as f64 * (size[1] + gap)]
}

/// Puts each instance on its bed and gives the beds, as the slicer does
/// when it loads a project (`MultipleBeds::update_shown_beds`,
/// `ModelObject::update_instances_print_volume_state`,
/// `BuildVolume::object_state`). A volume is on the first bed, of all there
/// can be, that has one of the volume's vertices over it; an instance is on
/// the bed of the first of its printed volumes that is on one. The beds
/// are those up to the last with anything on it, so a bed between two used
/// ones is there and empty.
///
/// Two things the slicer does are not done here. Where a triangle's edge
/// passes down through the bed's surface, it also counts the point where it
/// does; a part sunk into the bed with no vertex above the bed and over it
/// is then on no bed here. And for a bed that is not a rectangle it tests
/// the bed's own shape, where this tests the rectangle around it.
fn assign(bed: &BedShape, instances: &mut [Instance], meshes: &[pp_model::Mesh], sequential: bool) -> Vec<Bed> {
    /// What the slicer allows a vertex beyond the bed's edge, and below
    /// its surface (`BuildVolume::SceneEpsilon`).
    const SLACK: f64 = 1e-4;
    let (min, max) = bed.bounds();
    let origins: Vec<Point> = (0..MOST_BEDS).map(|index| origin(index, bed)).collect();
    let over = |index: usize, p: &[f64; 3]| {
        let at = origins[index];
        (0..2).all(|i| p[i] >= min[i] + at[i] - SLACK && p[i] <= max[i] + at[i] + SLACK)
    };

    for instance in instances.iter_mut() {
        let bed = instance.printed().find_map(|volume| {
            let to_world = volume.transform.then(&instance.transform);
            let mesh = &meshes[volume.mesh];
            // The first bed found so far: only earlier ones can better it.
            let mut first = None;
            for &v in mesh.triangles[volume.triangles.clone()].iter().flatten() {
                let p = mesh.vertices[v as usize];
                let p = to_world.apply([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
                if p[2] < -SLACK {
                    continue;
                }
                if let Some(index) = (0..first.unwrap_or(MOST_BEDS)).find(|&index| over(index, &p)) {
                    first = Some(index);
                    if index == 0 {
                        break;
                    }
                }
            }
            first
        });
        instance.bed = bed;
    }

    let count = instances.iter().filter_map(|i| i.bed).max().map_or(1, |last| last + 1);
    (0..count)
        .map(|index| Bed {
            origin: origins[index],
            instances: (0..instances.len()).filter(|&i| instances[i].bed == Some(index)).collect(),
            sequential,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beds_fill_a_growing_square() {
        let cells: Vec<_> = (0..9).map(cell).collect();
        assert_eq!(cells, vec![(0, 0), (1, 0), (0, 1), (1, 1), (2, 0), (2, 1), (0, 2), (1, 2), (2, 2)]);
    }

    #[test]
    fn the_gap_is_a_part_of_the_diagonal_up_to_100() {
        let xl = BedShape { outline: vec![[0.0, 0.0], [360.0, 0.0], [360.0, 360.0], [0.0, 360.0]] };
        assert_eq!(origin(1, &xl), [460.0, 0.0]);
        assert_eq!(origin(3, &xl), [460.0, 460.0]);
        let mini = BedShape { outline: vec![[0.0, 0.0], [180.0, 0.0], [180.0, 180.0], [0.0, 180.0]] };
        let gap = 180.0 * f64::sqrt(2.0) * 0.3;
        assert!((origin(2, &mini)[1] - (180.0 + gap)).abs() < 1e-9);
    }

    /// A project with a small triangle at each of `at`, one instance each.
    fn triangles_at(at: &[[f64; 3]]) -> (Vec<Instance>, Vec<pp_model::Mesh>) {
        let mesh = pp_model::Mesh { vertices: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]], triangles: vec![[0, 1, 2]] };
        let instances = at
            .iter()
            .map(|&by| Instance {
                name: String::new(),
                volumes: vec![Volume { mesh: 0, triangles: 0..1, transform: pp_model::Transform::IDENTITY, kind: VolumeKind::Part }],
                transform: pp_model::Transform::moved(by),
                printable: true,
                bed: None,
            })
            .collect();
        (instances, vec![mesh])
    }

    const XL: [Point; 4] = [[0.0, 0.0], [360.0, 0.0], [360.0, 360.0], [0.0, 360.0]];

    #[test]
    fn a_bed_between_two_used_ones_is_there_and_empty() {
        let bed = BedShape { outline: XL.to_vec() };
        // On bed 0, on bed 2 (above the first), and in the gap beside the first.
        let (mut instances, meshes) = triangles_at(&[[100.0, 100.0, 0.0], [100.0, 560.0, 0.0], [400.0, 100.0, 0.0]]);
        let beds = assign(&bed, &mut instances, &meshes, false);
        assert_eq!(instances.iter().map(|i| i.bed).collect::<Vec<_>>(), vec![Some(0), Some(2), None]);
        assert_eq!(beds.len(), 3);
        assert_eq!(beds.iter().map(|b| b.instances.clone()).collect::<Vec<_>>(), vec![vec![0], vec![], vec![1]]);
    }

    #[test]
    fn a_part_over_an_edge_is_on_the_bed_it_has_a_vertex_over() {
        let bed = BedShape { outline: XL.to_vec() };
        // Its corner at (355, 0): one vertex over bed 0, one in the gap.
        // And one with a vertex over bed 0 and one over bed 1 would be on 0.
        let (mut instances, meshes) = triangles_at(&[[355.0, 0.0, 0.0], [455.0, 0.0, 0.0], [100.0, 100.0, -50.0]]);
        assign(&bed, &mut instances, &meshes, false);
        // The second reaches from 455 to 465: over bed 1, which starts at 460.
        // The third is wholly under the bed's surface.
        assert_eq!(instances.iter().map(|i| i.bed).collect::<Vec<_>>(), vec![Some(0), Some(1), None]);
    }

    #[test]
    fn an_older_slicer_is_known_by_its_version() {
        assert!(before_2_9("PrusaSlicer-2.8.1"));
        assert!(before_2_9("PrusaSlicer-2.4.0-alpha3"));
        assert!(before_2_9("PrusaSlicer-1.41.2+linux64"));
        assert!(!before_2_9("PrusaSlicer-2.9.0"));
        assert!(!before_2_9("PrusaSlicer-2.9.7"));
        assert!(!before_2_9("PrusaSlicer-3.0.0-beta1"));
        assert!(!before_2_9("SuperSlicer-2.5.59"));
        assert!(!before_2_9(""));
    }

    #[test]
    fn settings_are_read_from_comment_lines() {
        let read = settings(b"; generated by PrusaSlicer\n\n; bed_shape = 0x0,250x0,250x210,0x210\n; skirts = 2\n");
        assert_eq!(read["bed_shape"], "0x0,250x0,250x210,0x210");
        assert_eq!(points(&read["bed_shape"]).unwrap(), vec![[0.0, 0.0], [250.0, 0.0], [250.0, 210.0], [0.0, 210.0]]);
        assert_eq!(nesting_settings(&read).skirt_loops, 2);
    }
}
