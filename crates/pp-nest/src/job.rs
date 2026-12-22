//! One bed of a project as a job for the nester (`docs/design.md` sections
//! 4 and 6).

use pp_model::{Project, Settings};
use pp_shadow::{Options, shadow};

use crate::{Item, Request, Turns};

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

    Ok(Job { request: Request { bed: project.bed.bounds(), set, spacing_mm, margin_mm, turns, seed: 0, tries: 1, time: None }, instances, notes })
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
