//! What Bambu Studio and OrcaSlicer add to a 3MF (`docs/design.md`
//! section 2, "Bambu Studio and OrcaSlicer"): their settings, what each
//! part of an object is, and the plates with the instances on each.

use std::collections::HashMap;

use pp_model::{Bed, BedShape, Instance, Point, Project, Settings, Slicer, Volume, VolumeKind};
use serde_json::Value;

use crate::xml::{self, Node};
use crate::{Archive, Built, Error};

pub(crate) const SETTINGS: &str = "Metadata/project_settings.config";
pub(crate) const OBJECTS: &str = "Metadata/model_settings.config";

/// The gap between plates, as a part of a plate's size
/// (`LOGICAL_PART_PLATE_GAP`).
const PLATE_GAP: f64 = 1.0 / 5.0;

/// `print_sequence`, for the project and for a plate.
const BY_OBJECT: &str = "by object";
const BY_LAYER: &str = "by layer";

pub(crate) fn project(archive: &mut Archive, built: Built) -> Result<Project, Error> {
    let bad = |what: String| Error::Bad { file: SETTINGS.to_owned(), what };
    let settings: Value = serde_json::from_slice(&archive.needed(SETTINGS)?).map_err(|e| bad(format!("is not JSON that can be read: {e}")))?;
    let outline = points(&list(&settings, "printable_area")).filter(|o| o.len() >= 3);
    let bed = BedShape { outline: outline.ok_or_else(|| bad("has no printable_area that is a polygon".into()))? };

    let notes = notes(&archive.needed(OBJECTS)?)?;
    if notes.plates.is_empty() {
        return Err(Error::Bad { file: OBJECTS.to_owned(), what: "names no plate".into() });
    }

    // Which plate each instance is on: a plate names an object and which
    // of the object's build items, counted from 0.
    let mut on_plate: HashMap<(u32, usize), usize> = HashMap::new();
    for (plate, note) in notes.plates.iter().enumerate() {
        for &instance in &note.instances {
            on_plate.entry(instance).or_insert(plate);
        }
    }

    let mut seen: HashMap<u32, usize> = HashMap::new();
    let mut instances = Vec::with_capacity(built.placed.len());
    for placed in &built.placed {
        let note = notes.objects.get(&placed.object);
        let volumes = placed
            .leaves
            .iter()
            .map(|leaf| Volume {
                mesh: leaf.mesh,
                triangles: 0..built.meshes[leaf.mesh].triangles.len(),
                transform: leaf.transform,
                // A part the slicer says nothing of is printed.
                kind: note.and_then(|n| n.parts.get(&leaf.object)).copied().unwrap_or(VolumeKind::Part),
            })
            .collect();
        let nth = seen.entry(placed.object).or_insert(0);
        instances.push(Instance {
            name: note.map(|n| n.name.clone()).unwrap_or_default(),
            volumes,
            transform: placed.transform,
            printable: placed.printable,
            bed: on_plate.get(&(placed.object, *nth)).copied(),
        });
        *nth += 1;
    }

    // A plate's own word on printing by object, or else the project's
    // (`PartPlate::get_real_print_seq`).
    let by_object = text(&settings, "print_sequence") == BY_OBJECT;
    let beds = (0..notes.plates.len())
        .map(|plate| Bed {
            origin: origin(plate, notes.plates.len(), &bed),
            instances: (0..instances.len()).filter(|&i| instances[i].bed == Some(plate)).collect(),
            sequential: notes.plates[plate].by_object.unwrap_or(by_object),
        })
        .collect();
    Ok(Project { slicer: Slicer::Bambu, bed, settings: nesting_settings(&settings), meshes: built.meshes, instances, beds })
}

/// A setting as text: the settings are strings, or lists of strings with
/// one for each extruder or filament, of which the first is taken.
fn text<'a>(settings: &'a Value, key: &str) -> &'a str {
    match &settings[key] {
        Value::String(text) => text,
        Value::Array(list) => list.first().and_then(Value::as_str).unwrap_or_default(),
        _ => "",
    }
}

fn list<'a>(settings: &'a Value, key: &str) -> Vec<&'a str> {
    settings[key].as_array().map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// `["0x0", "256x0", "256x256", "0x256"]`.
fn points(list: &[&str]) -> Option<Vec<Point>> {
    list.iter()
        .map(|point| {
            let (x, y) = point.trim().split_once('x')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        })
        .collect()
}

fn nesting_settings(settings: &Value) -> Settings {
    let number = |key: &str| text(settings, key).parse::<f64>().unwrap_or(0.0);
    Settings {
        brim_type: text(settings, "brim_type").to_owned(),
        brim_width_mm: number("brim_width"),
        skirt_loops: number("skirt_loops") as u32,
        skirt_distance_mm: number("skirt_distance"),
        wipe_tower: text(settings, "enable_prime_tower") == "1",
        extruders: list(settings, "nozzle_diameter").len(),
        kept_areas: kept_areas(&points(&list(settings, "bed_exclude_area")).unwrap_or_default()),
    }
}

/// `bed_exclude_area` is rectangles, four points to each, and each is
/// taken as the box around its four (`PartPlate::calc_bounding_boxes`).
fn kept_areas(points: &[Point]) -> Vec<Vec<Point>> {
    points
        .chunks_exact(4)
        .map(|four| {
            let low = [0, 1].map(|i| four.iter().map(|p| p[i]).fold(f64::MAX, f64::min));
            let high = [0, 1].map(|i| four.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
            vec![low, [high[0], low[1]], high, [low[0], high[1]]]
        })
        .collect()
}

struct ObjectNote {
    name: String,
    /// What each part is, by the id of the object holding its mesh.
    parts: HashMap<u32, VolumeKind>,
}

#[derive(Debug, Default, PartialEq)]
struct PlateNote {
    /// Its `plater_id`, from 1.
    number: usize,
    /// The instances on it, each an object's id and which of the object's
    /// instances.
    instances: Vec<(u32, usize)>,
    /// Its own `print_sequence`, when it has one that is not the
    /// project's.
    by_object: Option<bool>,
}

#[derive(Default)]
struct Notes {
    /// By the id of the object a build item names.
    objects: HashMap<u32, ObjectNote>,
    /// In the order of their `plater_id`s.
    plates: Vec<PlateNote>,
}

fn notes(bytes: &[u8]) -> Result<Notes, Error> {
    let mut objects: HashMap<u32, ObjectNote> = HashMap::new();
    // An instance's object and index come as two elements.
    let mut plates: Vec<PlateNote> = Vec::new();
    let mut object: Option<u32> = None;
    let mut in_part = false;
    let mut in_plate = false;
    let mut instance: Option<(Option<u32>, usize)> = None;
    xml::walk(OBJECTS, bytes, |node| match node {
        Node::Open { name: "object", attributes } => {
            object = attributes.get("id").and_then(|id| id.parse().ok());
            if let Some(id) = object {
                objects.insert(id, ObjectNote { name: String::new(), parts: HashMap::new() });
            }
        }
        Node::Open { name: "part", attributes } => {
            in_part = true;
            let id = attributes.get("id").and_then(|id| id.parse::<u32>().ok());
            if let (Some(note), Some(id)) = (object.and_then(|o| objects.get_mut(&o)), id) {
                note.parts.insert(id, volume_kind(attributes.get("subtype").map(String::as_str).unwrap_or_default()));
            }
        }
        Node::Open { name: "plate", .. } => {
            in_plate = true;
            plates.push(PlateNote { number: plates.len() + 1, ..PlateNote::default() });
        }
        Node::Open { name: "model_instance", .. } if in_plate => instance = Some((None, 0)),
        Node::Open { name: "metadata", attributes } => {
            let (Some(key), Some(value)) = (attributes.get("key"), attributes.get("value")) else { return };
            if let Some(found) = instance.as_mut() {
                match key.as_str() {
                    "object_id" => found.0 = value.parse().ok(),
                    "instance_id" => found.1 = value.parse().unwrap_or(0),
                    _ => {}
                }
            } else if in_plate {
                let Some(plate) = plates.last_mut() else { return };
                match (key.as_str(), value.as_str()) {
                    ("plater_id", number) => plate.number = number.parse().unwrap_or(plate.number),
                    ("print_sequence", BY_OBJECT) => plate.by_object = Some(true),
                    ("print_sequence", BY_LAYER) => plate.by_object = Some(false),
                    _ => {}
                }
            } else if let Some(note) = object.and_then(|o| objects.get_mut(&o)).filter(|_| !in_part)
                && key == "name"
            {
                note.name.clone_from(value);
            }
        }
        Node::Close { name: "model_instance" } => {
            if let (Some((Some(object), index)), Some(plate)) = (instance.take(), plates.last_mut()) {
                plate.instances.push((object, index));
            }
        }
        Node::Close { name: "part" } => in_part = false,
        Node::Close { name: "plate" } => in_plate = false,
        Node::Close { name: "object" } => object = None,
        _ => {}
    })?;
    plates.sort_by_key(|plate| plate.number);
    Ok(Notes { objects, plates })
}

/// A kind this tool has not heard of is taken for a part: its shadow then
/// counts, which wastes room at worst.
fn volume_kind(word: &str) -> VolumeKind {
    match word {
        "negative_part" => VolumeKind::Negative,
        "modifier_part" => VolumeKind::Modifier,
        "support_blocker" => VolumeKind::SupportBlocker,
        "support_enforcer" => VolumeKind::SupportEnforcer,
        _ => VolumeKind::Part,
    }
}

/// How many plates are in a row when there are `count` of them: the square
/// root, rounded up (`compute_colum_count`).
fn columns(count: usize) -> usize {
    (1..).find(|cols| cols * cols >= count).unwrap_or(1)
}

/// Where plate `index` (from 0) of `count` has its origin
/// (`PartPlateList::compute_shape_position`): rows run down.
fn origin(index: usize, count: usize, bed: &BedShape) -> Point {
    let size = bed.size();
    let cols = columns(count.max(1));
    let (row, col) = (index / cols, index % cols);
    // Taken from 0, so that the first row is at 0 and not at -0.
    [col as f64 * size[0] * (1.0 + PLATE_GAP), 0.0 - row as f64 * size[1] * (1.0 + PLATE_GAP)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plates_run_in_rows_of_the_square_root() {
        assert_eq!([1, 2, 3, 4, 5, 9, 10].map(columns), [1, 2, 2, 2, 3, 3, 4]);
        let a1 = BedShape { outline: vec![[0.0, 0.0], [256.0, 0.0], [256.0, 256.0], [0.0, 256.0]] };
        assert_eq!(origin(0, 4, &a1), [0.0, 0.0]);
        let second = origin(1, 4, &a1);
        assert!((second[0] - 307.2).abs() < 1e-9 && second[1] == 0.0);
        let fourth = origin(3, 4, &a1);
        assert!((fourth[0] - 307.2).abs() < 1e-9 && (fourth[1] + 307.2).abs() < 1e-9);
    }

    #[test]
    fn settings_are_strings_or_lists_of_them() {
        let settings: Value = serde_json::from_str(
            r#"{"printable_area": ["0x0", "256x0", "256x256", "0x256"], "print_sequence": "by object",
                "brim_width": "5", "nozzle_diameter": ["0.4"], "enable_prime_tower": "1",
                "bed_exclude_area": ["0x0", "18x0", "18x28", "0x28"]}"#,
        )
        .unwrap();
        assert_eq!(points(&list(&settings, "printable_area")).unwrap()[2], [256.0, 256.0]);
        let read = nesting_settings(&settings);
        assert!(read.wipe_tower);
        assert_eq!((read.brim_width_mm, read.extruders), (5.0, 1));
        assert_eq!(read.kept_areas, vec![vec![[0.0, 0.0], [18.0, 0.0], [18.0, 28.0], [0.0, 28.0]]]);
    }

    #[test]
    fn kept_areas_are_boxes_of_four_points() {
        let two = [[0.0, 0.0], [18.0, 0.0], [18.0, 28.0], [0.0, 28.0], [200.0, 240.0], [256.0, 240.0], [256.0, 256.0], [200.0, 256.0]];
        let areas = kept_areas(&two);
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[1], vec![[200.0, 240.0], [256.0, 240.0], [256.0, 256.0], [200.0, 256.0]]);
        // Points left over from a group of four are no area.
        assert_eq!(kept_areas(&two[..6]).len(), 1);
    }

    #[test]
    fn plates_and_parts_are_read() {
        let read = notes(
            br#"<config>
  <object id="7">
    <metadata key="name" value="cover"/>
    <part id="6" subtype="normal_part"><metadata key="name" value="inner name"/></part>
    <part id="9" subtype="modifier_part"/>
  </object>
  <plate>
    <metadata key="plater_id" value="2"/>
    <metadata key="print_sequence" value="by object"/>
    <model_instance><metadata key="object_id" value="7"/><metadata key="instance_id" value="0"/></model_instance>
  </plate>
  <plate>
    <metadata key="plater_id" value="1"/>
  </plate>
</config>"#,
        )
        .unwrap();
        assert_eq!(read.objects[&7].name, "cover");
        assert_eq!(read.objects[&7].parts[&6], VolumeKind::Part);
        assert_eq!(read.objects[&7].parts[&9], VolumeKind::Modifier);
        assert_eq!(
            read.plates,
            vec![
                PlateNote { number: 1, instances: vec![], by_object: None },
                PlateNote { number: 2, instances: vec![(7, 0)], by_object: Some(true) },
            ]
        );
    }
}
