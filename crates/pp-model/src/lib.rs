//! The project a slicer's file holds (`docs/design.md` section 4), the same
//! whichever slicer wrote it: a bed's shape, the beds, the instances on
//! them and the meshes they are made of. Reading and writing files is
//! `pp-3mf`'s; this crate has no I/O.

mod project;
mod transform;

pub use project::{Bed, BedShape, Instance, Mesh, Part, Point, Project, Replica, Settings, Slicer, Volume, VolumeKind};
pub use transform::Transform;
