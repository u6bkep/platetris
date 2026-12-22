//! One bed of a project as a job for the nester (`docs/design.md` sections
//! 4 and 6).

use pt_model::{Project, Replica, Settings, Transform};
use pt_shadow::{Options, shadow};

use crate::{Item, Layout, Request, Turns};

/// The spacing and margin first offered for a project. They are the
/// user's to change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offered {
    pub spacing_mm: f64,
    pub margin_mm: f64,
}

/// The least spacing offered: enough that two parts do not fuse.
const LEAST_SPACING_MM: f64 = 2.0;
/// A skirt's loops are taken to be this wide each. The line's true width
/// is not read from the project.
const SKIRT_LOOP_MM: f64 = 0.5;

/// What a project's settings say of the room a part needs.
///
/// A brim lies about every part, so two parts are offered twice its width
/// apart, and no less than 2 mm. A skirt goes once about them all, beyond
/// the brims: the margin offered is the brim and then the skirt. A brim
/// whose width the slicer works out for itself (Bambu Studio's
/// `auto_brim`) has no width in the settings and is offered no room.
pub fn offered(settings: &Settings) -> Offered {
    let brim = match settings.brim_type.as_str() {
        "no_brim" | "inner_only" | "auto_brim" => 0.0,
        _ => settings.brim_width_mm.max(0.0),
    };
    let skirt = if settings.skirt_loops > 0 { settings.skirt_distance_mm.max(0.0) + f64::from(settings.skirt_loops) * SKIRT_LOOP_MM } else { 0.0 };
    Offered { spacing_mm: LEAST_SPACING_MM.max(2.0 * brim), margin_mm: brim + skirt }
}

/// Why a bed is not nested.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    NoSuchBed,
    /// Nothing on the bed is printed.
    Empty,
    /// Its objects are printed one at a time: their shadows are not what
    /// limits how many fit (section 6, "What is refused").
    OneAtATime,
    /// The bed is not a rectangle.
    NotARectangle,
    /// An instance on the bed has no shadow: it has no area seen from
    /// above, or a vertex of it is nowhere.
    NoShadow { instance: String },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchBed => f.write_str("the project has no such bed"),
            Self::Empty => f.write_str("nothing on the bed is printed"),
            Self::OneAtATime => f.write_str("the bed's objects are printed one at a time, each to its full height: what limits how many fit is the printer's head and gantry, not the parts' outlines"),
            Self::NotARectangle => f.write_str("the bed is not a rectangle"),
            Self::NoShadow { instance } => write!(f, "\"{instance}\" has no outline on the bed"),
        }
    }
}
impl std::error::Error for Refused {}

/// What the user should know of a job that is nested all the same.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// The wipe tower is switched on and the printer has more than one
    /// extruder. If the print uses more than one material a tower is
    /// printed, and no room is left for it.
    WipeTower,
    /// The printer keeps part of the bed for itself, and parts may be put
    /// there.
    KeptAreas,
    /// A part's shadow is in several pieces: it is nested as their convex
    /// hull, and the room between them is wasted.
    InPieces { item: usize, pieces: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// Which of the project's beds.
    pub bed: usize,
    /// To be given to [`crate::nest`]. Its seed, tries and time are the
    /// caller's to set.
    pub request: Request,
    /// For each item of the request's set, the bed's instances of that
    /// part, as indices into the project's. The item's outline is the
    /// shadow of the first of them, in the bed's own frame: a [`Placed`]
    /// of the item turns and moves that instance, less the bed's origin.
    ///
    /// [`Placed`]: crate::Placed
    pub instances: Vec<Vec<usize>>,
    pub notes: Vec<Note>,
}

/// The job of filling one bed of a project with its own set.
pub fn job(project: &Project, bed: usize, spacing_mm: f64, margin_mm: f64, turns: Turns, shadows: &Options) -> Result<Job, Refused> {
    let on = project.beds.get(bed).ok_or(Refused::NoSuchBed)?;
    if on.sequential {
        return Err(Refused::OneAtATime);
    }
    if !project.bed.is_rectangle() {
        return Err(Refused::NotARectangle);
    }

    let mut notes = Vec::new();
    if project.settings.wipe_tower && project.settings.extruders > 1 {
        notes.push(Note::WipeTower);
    }
    if !project.settings.kept_areas.is_empty() {
        notes.push(Note::KeptAreas);
    }

    let mut set = Vec::new();
    let mut instances = Vec::new();
    for part in project.parts() {
        let here: Vec<usize> = part.instances.iter().copied().filter(|&i| project.instances[i].bed == Some(bed) && project.instances[i].printable).collect();
        let Some(&first) = here.first() else { continue };
        let instance = &project.instances[first];
        let cast = shadow(instance, &project.meshes, shadows).ok_or_else(|| Refused::NoShadow { instance: instance.name.clone() })?;
        if cast.pieces > 1 {
            notes.push(Note::InPieces { item: set.len(), pieces: cast.pieces });
        }
        set.push(Item { outline: cast.outline.iter().map(|p| [p[0] - on.origin[0], p[1] - on.origin[1]]).collect(), count: here.len() });
        instances.push(here);
    }
    if set.is_empty() {
        return Err(Refused::Empty);
    }

    Ok(Job { bed, request: Request { bed: project.bed.bounds(), set, spacing_mm, margin_mm, turns, seed: 0, tries: 1, time: None }, instances, notes })
}

impl Job {
    /// The bed as it lies now, as a layout of one set: each of the bed's
    /// printed instances is its part's outline, turned and moved from
    /// where the first of them lies. An instance that is turned to the
    /// first in no way a layout can say (it cannot be, being of one part)
    /// is left where the first is.
    pub fn lies(&self, project: &Project) -> Layout {
        let origin = project.beds[self.bed].origin;
        let mut placed = Vec::new();
        for (item, instances) in self.instances.iter().enumerate() {
            let first = &project.instances[instances[0]].transform;
            let at = [first.translation[0] - origin[0], first.translation[1] - origin[1]];
            for &instance in instances {
                let other = &project.instances[instance].transform;
                let turn_deg = first.turn_to(other).unwrap_or(0.0);
                let (sin, cos) = turn_deg.to_radians().sin_cos();
                // A point of the first is `at` and what its mesh adds;
                // the other has the same added, turned, to its own place.
                let move_mm = [other.translation[0] - origin[0] - (cos * at[0] - sin * at[1]), other.translation[1] - origin[1] - (sin * at[0] + cos * at[1])];
                placed.push(crate::Placed { item, turn_deg, move_mm });
            }
        }
        Layout { sets: 1, placed }
    }

    /// The instances that a layout of this job's request puts on the bed,
    /// in place of the bed's own printed ones (section 7): each of those
    /// copied once for every set, the layout's places for a part dealt
    /// out among the bed's instances of it.
    ///
    /// A copy lies as the layout has its part, which is as the first of
    /// the bed's instances of the part lay, turned and moved; it keeps its
    /// own instance's height above the bed.
    pub fn replicas(&self, project: &Project, layout: &Layout) -> Vec<Replica> {
        let origin = project.beds[self.bed].origin;
        let mut dealt = vec![0; self.instances.len()];
        layout
            .placed
            .iter()
            .map(|placed| {
                let of_part = &self.instances[placed.item];
                let of = of_part[dealt[placed.item] % of_part.len()];
                dealt[placed.item] += 1;
                // The item's outline is the first instance's shadow less
                // the bed's origin, and the place is of that outline.
                let mut transform = project.instances[of_part[0]]
                    .transform
                    .then(&Transform::moved([-origin[0], -origin[1], 0.0]))
                    .then(&Transform::about_z(placed.turn_deg))
                    .then(&Transform::moved([placed.move_mm[0] + origin[0], placed.move_mm[1] + origin[1], 0.0]));
                transform.translation[2] = project.instances[of].transform.translation[2];
                Replica { of, transform }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(brim_type: &str, brim_width_mm: f64, skirt_loops: u32, skirt_distance_mm: f64) -> Settings {
        Settings { brim_type: brim_type.into(), brim_width_mm, skirt_loops, skirt_distance_mm, ..Settings::default() }
    }

    #[test]
    fn with_no_brim_or_skirt_the_least_spacing_is_offered() {
        assert_eq!(offered(&settings("outer_only", 0.0, 0, 6.0)), Offered { spacing_mm: 2.0, margin_mm: 0.0 });
        assert_eq!(offered(&settings("no_brim", 5.0, 0, 2.0)), Offered { spacing_mm: 2.0, margin_mm: 0.0 });
        // Its width is the slicer's to work out, and is not this one.
        assert_eq!(offered(&settings("auto_brim", 5.0, 0, 2.0)), Offered { spacing_mm: 2.0, margin_mm: 0.0 });
    }

    #[test]
    fn a_brim_is_given_room_on_both_parts_and_at_the_edge() {
        assert_eq!(offered(&settings("outer_only", 5.0, 0, 2.0)), Offered { spacing_mm: 10.0, margin_mm: 5.0 });
        assert_eq!(offered(&settings("outer_only", 0.5, 0, 2.0)), Offered { spacing_mm: 2.0, margin_mm: 0.5 });
    }

    #[test]
    fn a_skirt_is_given_room_at_the_edge_beyond_the_brim() {
        assert_eq!(offered(&settings("no_brim", 0.0, 2, 6.0)), Offered { spacing_mm: 2.0, margin_mm: 7.0 });
        assert_eq!(offered(&settings("outer_and_inner", 3.0, 1, 2.0)), Offered { spacing_mm: 6.0, margin_mm: 5.5 });
    }
}
