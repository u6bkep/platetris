//! What a slicer's project holds (`docs/design.md` section 4).

use std::ops::Range;

use crate::Transform;

/// A point on the bed, in millimetres.
pub type Point = [f64; 2];

/// Which slicer's files the project is read from and written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slicer {
    Prusa,
    /// Bambu Studio and what is built on it (OrcaSlicer): one format.
    Bambu,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub slicer: Slicer,
    pub bed: BedShape,
    pub settings: Settings,
    pub meshes: Vec<Mesh>,
    /// In the order of the file's build items.
    pub instances: Vec<Instance>,
    /// By index; a bed with nothing on it is still here.
    pub beds: Vec<Bed>,
}

/// The printable area of one bed, as the printer's settings give it: a
/// polygon in the bed's own frame.
#[derive(Clone, Debug, PartialEq)]
pub struct BedShape {
    pub outline: Vec<Point>,
}

impl BedShape {
    /// The least and greatest corners of the outline.
    pub fn bounds(&self) -> (Point, Point) {
        let mut min = [f64::MAX; 2];
        let mut max = [f64::MIN; 2];
        for p in &self.outline {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        (min, max)
    }

    pub fn size(&self) -> Point {
        let (min, max) = self.bounds();
        [max[0] - min[0], max[1] - min[1]]
    }

    /// Whether the outline is its own bounding rectangle: every corner of
    /// it at a corner of the rectangle, and all four corners there.
    pub fn is_rectangle(&self) -> bool {
        let (min, max) = self.bounds();
        let corner = |p: &Point| (0..2).all(|i| (p[i] - min[i]).abs() < 1e-6 || (p[i] - max[i]).abs() < 1e-6);
        let has = |x: f64, y: f64| self.outline.iter().any(|p| (p[0] - x).abs() < 1e-6 && (p[1] - y).abs() < 1e-6);
        self.outline.iter().all(corner) && has(min[0], min[1]) && has(max[0], min[1]) && has(max[0], max[1]) && has(min[0], max[1])
    }
}

/// The settings of the project that bear on nesting. Each is as the file
/// has it; what to make of them is the nester's business.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The brim's kind, in the slicer's own word (`outer_only`, `auto_brim`,
    /// `no_brim`).
    pub brim_type: String,
    pub brim_width_mm: f64,
    pub skirt_loops: u32,
    pub skirt_distance_mm: f64,
    /// The wipe (or prime) tower is switched on. Whether one is printed
    /// also depends on how many materials the print uses.
    pub wipe_tower: bool,
    pub extruders: usize,
    /// Areas of the bed the printer keeps for itself, in the bed's frame.
    pub kept_areas: Vec<Vec<Point>>,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

/// What a volume is to the print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VolumeKind {
    /// Printed.
    Part,
    /// Cut out of the parts it meets.
    Negative,
    /// Changes the settings where it lies; not itself printed.
    Modifier,
    SupportBlocker,
    SupportEnforcer,
}

impl VolumeKind {
    pub fn printed(self) -> bool {
        self == Self::Part
    }
}

/// Some triangles of a mesh, placed in their object's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// Index into [`Project::meshes`].
    pub mesh: usize,
    /// Which of the mesh's triangles.
    pub triangles: Range<usize>,
    pub transform: Transform,
    pub kind: VolumeKind,
}

/// One thing on the bed (or off it): an object's volumes, placed.
#[derive(Clone, Debug)]
pub struct Instance {
    pub name: String,
    pub volumes: Vec<Volume>,
    /// From the object's frame to the slicer's world.
    pub transform: Transform,
    pub printable: bool,
    /// The bed it is on, if any.
    pub bed: Option<usize>,
}

impl Instance {
    /// The volumes that are printed.
    pub fn printed(&self) -> impl Iterator<Item = &Volume> {
        self.volumes.iter().filter(|v| v.kind.printed())
    }

    /// The least and greatest corners of the printed volumes, in the
    /// slicer's world. `None` when nothing of it is printed.
    pub fn bounds(&self, meshes: &[Mesh]) -> Option<([f64; 3], [f64; 3])> {
        let mut min = [f64::MAX; 3];
        let mut max = [f64::MIN; 3];
        let mut any = false;
        for volume in self.printed() {
            let to_world = volume.transform.then(&self.transform);
            let mesh = &meshes[volume.mesh];
            for triangle in &mesh.triangles[volume.triangles.clone()] {
                for &v in triangle {
                    let p = mesh.vertices[v as usize];
                    let p = to_world.apply([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
                    for i in 0..3 {
                        min[i] = min[i].min(p[i]);
                        max[i] = max[i].max(p[i]);
                    }
                    any = true;
                }
            }
        }
        any.then_some((min, max))
    }
}

/// An instance to be written to a project: a copy of one it has, placed
/// elsewhere (`docs/design.md` section 7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Replica {
    /// Index into [`Project::instances`]: the instance it is a copy of,
    /// volumes, name and all that the slicer keeps for it.
    pub of: usize,
    /// From the object's frame to the slicer's world.
    pub transform: Transform,
}

/// A bed (a "plate" in Bambu Studio).
#[derive(Clone, Debug, PartialEq)]
pub struct Bed {
    /// Where the bed's own origin is in the slicer's world.
    pub origin: Point,
    /// Indices into [`Project::instances`].
    pub instances: Vec<usize>,
    /// Its objects are printed one at a time, each to its full height.
    /// PrusaSlicer sets this for the whole project, Bambu Studio for each
    /// plate.
    pub sequential: bool,
}

/// Instances that are the same part: the same volumes, placed alike but
/// for a turn about Z and a move (`docs/design.md` section 4).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Indices into [`Project::instances`], the first of them first.
    pub instances: Vec<usize>,
}

impl Project {
    /// The project's parts, in the order their first instances come.
    /// Instances nothing of which is printed are no part.
    pub fn parts(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        for (i, instance) in self.instances.iter().enumerate() {
            if instance.printed().next().is_none() {
                continue;
            }
            let same = parts.iter_mut().find(|part| same_part(&self.instances[part.instances[0]], instance));
            match same {
                Some(part) => part.instances.push(i),
                None => parts.push(Part { instances: vec![i] }),
            }
        }
        parts
    }

    /// A bed's set: how many of each part are on it, as `(part, count)`
    /// with `part` an index into `parts`, parts it has none of left out.
    /// An instance marked not to be printed is in no set.
    pub fn set(&self, bed: usize, parts: &[Part]) -> Vec<(usize, usize)> {
        let counts = |i: &&usize| self.instances[**i].bed == Some(bed) && self.instances[**i].printable;
        parts
            .iter()
            .enumerate()
            .map(|(p, part)| (p, part.instances.iter().filter(counts).count()))
            .filter(|&(_, count)| count > 0)
            .collect()
    }
}

fn same_part(a: &Instance, b: &Instance) -> bool {
    let (a_volumes, b_volumes): (Vec<_>, Vec<_>) = (a.printed().collect(), b.printed().collect());
    a_volumes.len() == b_volumes.len()
        && a_volumes
            .iter()
            .zip(&b_volumes)
            .all(|(x, y)| x.mesh == y.mesh && x.triangles == y.triangles && x.transform.near(&y.transform))
        && a.transform.turn_to(&b.transform).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(mesh: usize, transform: Transform, bed: Option<usize>) -> Instance {
        Instance {
            name: String::new(),
            volumes: vec![Volume { mesh, triangles: 0..1, transform: Transform::IDENTITY, kind: VolumeKind::Part }],
            transform,
            printable: true,
            bed,
        }
    }

    fn project(instances: Vec<Instance>) -> Project {
        Project {
            slicer: Slicer::Prusa,
            bed: BedShape { outline: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]] },
            settings: Settings::default(),
            meshes: Vec::new(),
            instances,
            beds: Vec::new(),
        }
    }

    #[test]
    fn turned_and_moved_copies_are_one_part() {
        let tipped = Transform { linear: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]], translation: [0.0; 3] };
        let p = project(vec![
            instance(0, Transform::IDENTITY, Some(0)),
            instance(1, Transform::IDENTITY, Some(0)),
            instance(0, Transform::about_z(40.0).then(&Transform::moved([9.0, 2.0, 0.0])), Some(0)),
            instance(0, tipped, Some(1)),
        ]);
        let parts = p.parts();
        assert_eq!(parts, vec![Part { instances: vec![0, 2] }, Part { instances: vec![1] }, Part { instances: vec![3] }]);
        assert_eq!(p.set(0, &parts), vec![(0, 2), (1, 1)]);
        assert_eq!(p.set(1, &parts), vec![(2, 1)]);
    }

    #[test]
    fn what_is_not_printed_is_in_no_set() {
        let mut off = instance(0, Transform::moved([5.0, 0.0, 0.0]), Some(0));
        off.printable = false;
        let p = project(vec![instance(0, Transform::IDENTITY, Some(0)), off]);
        let parts = p.parts();
        assert_eq!(parts, vec![Part { instances: vec![0, 1] }]);
        assert_eq!(p.set(0, &parts), vec![(0, 1)]);
    }

    #[test]
    fn a_modifier_alone_is_no_part() {
        let mut only_modifier = instance(0, Transform::IDENTITY, Some(0));
        only_modifier.volumes[0].kind = VolumeKind::Modifier;
        assert!(project(vec![only_modifier]).parts().is_empty());
    }

    #[test]
    fn a_rectangle_is_known() {
        let square = BedShape { outline: vec![[0.0, 0.0], [360.0, 0.0], [360.0, 360.0], [0.0, 360.0]] };
        assert!(square.is_rectangle());
        assert_eq!(square.size(), [360.0, 360.0]);
        let cut = BedShape { outline: vec![[0.0, 0.0], [360.0, 0.0], [360.0, 300.0], [300.0, 360.0], [0.0, 360.0]] };
        assert!(!cut.is_rectangle());
    }
}
