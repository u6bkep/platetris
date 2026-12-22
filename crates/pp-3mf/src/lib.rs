//! Reads the 3MF projects PrusaSlicer and Bambu Studio save
//! (`docs/design.md` section 2) into a [`pp_model::Project`].
//!
//! [`read`] is the whole of it. What the two formats share, the model
//! files and what each build item is made of, is read here and in `model`;
//! what each slicer adds (its settings, which volume is what, which bed an
//! instance is on) is in `prusa` and `bambu`.

mod bambu;
mod model;
mod prusa;
mod write;
mod xml;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{Cursor, Read, Write};

use pp_model::{Mesh, Project, Transform};
use zip::ZipArchive;
use zip::result::ZipError;

use model::{ModelFile, Object};

pub use write::{Rewrite, write};

#[derive(Debug)]
pub enum Error {
    /// The bytes are not a zip archive that can be read.
    NotAnArchive(String),
    /// The archive lacks a file every project has.
    Missing(String),
    /// A file of the archive does not say what it should. `what` goes
    /// after the file's name: "has a vertex that is not three numbers".
    Bad { file: String, what: String },
    /// The model is in a unit other than millimetres, which neither slicer
    /// writes.
    Unit(String),
    /// A 3MF, but not a project of a slicer this tool knows: it has no
    /// bed.
    UnknownSlicer,
    /// Saved by a PrusaSlicer from before 2.9.0, which laid beds out
    /// another way. `by` is the slicer and its version.
    Older { by: String },
    /// What [`write`] was asked cannot be written, and why.
    CannotWrite(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnArchive(why) => write!(f, "The file is not a 3MF: {why}."),
            Self::Missing(file) => write!(f, "The file is not a whole project: it has no {file}."),
            Self::Bad { file, what } => write!(f, "{file} {what}."),
            Self::Unit(unit) => write!(f, "The model is in {unit}, not millimetres."),
            Self::Older { by } => write!(f, "The project was saved by {by}. Before 2.9.0 PrusaSlicer laid its beds out another way: open the project in a current PrusaSlicer and save it again."),
            Self::CannotWrite(why) => write!(f, "The project cannot be written: {why}."),
            Self::UnknownSlicer => f.write_str("The file is a 3MF, but not a project saved by PrusaSlicer, Bambu Studio or OrcaSlicer: it has no printer's settings."),
        }
    }
}

impl std::error::Error for Error {}

/// Reads a project from a 3MF's bytes.
pub fn read(bytes: &[u8]) -> Result<Project, Error> {
    let mut archive = Archive::open(bytes)?;
    if archive.has(prusa::SETTINGS) {
        let built = build(&mut archive)?;
        prusa::project(&mut archive, built)
    } else if archive.has(bambu::SETTINGS) {
        let built = build(&mut archive)?;
        bambu::project(&mut archive, built)
    } else {
        Err(Error::UnknownSlicer)
    }
}

/// The archive, and its files by name.
pub(crate) struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
}

impl<'a> Archive<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self, Error> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| Error::NotAnArchive(e.to_string()))?;
        Ok(Self { zip })
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.zip.index_for_name(name).is_some()
    }

    /// A file's bytes, unpacked; `None` when the archive has no such file.
    pub(crate) fn file(&mut self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let mut file = match self.zip.by_name(name) {
            Ok(file) => file,
            Err(ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(Error::Bad { file: name.to_owned(), what: format!("cannot be unpacked: {e}") }),
        };
        let mut bytes = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut bytes).map_err(|e| Error::Bad { file: name.to_owned(), what: format!("cannot be unpacked: {e}") })?;
        Ok(Some(bytes))
    }

    /// The archive again, its entries as they are but for those `changed`,
    /// which have the bytes given, and those `dropped`. An entry that is
    /// kept is copied as it is packed, not unpacked and packed again.
    pub(crate) fn repacked(&mut self, changed: &HashMap<String, Vec<u8>>, dropped: &HashSet<String>) -> Result<Vec<u8>, Error> {
        let cannot = |e: &dyn fmt::Display| Error::CannotWrite(format!("the archive could not be packed: {e}"));
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for index in 0..self.zip.len() {
            let entry = self.zip.by_index_raw(index).map_err(|e| cannot(&e))?;
            let name = entry.name().map_err(|e| cannot(&e))?.into_owned();
            if dropped.contains(&name) {
                continue;
            }
            match changed.get(&name) {
                Some(bytes) => {
                    drop(entry);
                    out.start_file(name, options).map_err(|e| cannot(&e))?;
                    out.write_all(bytes).map_err(|e| cannot(&e))?;
                }
                None => out.raw_copy_file(entry).map_err(|e| cannot(&e))?,
            }
        }
        Ok(out.finish().map_err(|e| cannot(&e))?.into_inner())
    }

    /// A file every project has.
    pub(crate) fn needed(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        self.file(name)?.ok_or_else(|| Error::Missing(name.to_owned()))
    }
}

/// A mesh a build item is made of, where the item's object puts it.
pub(crate) struct Leaf {
    /// Index into [`Built::meshes`].
    pub mesh: usize,
    /// The id of the object that holds the mesh, in its own model file.
    pub object: u32,
    /// From the mesh's frame to the frame of the build item's object.
    pub transform: Transform,
}

/// A build item, its object followed down to its meshes.
pub(crate) struct Placed {
    /// The id of the object the item names.
    pub object: u32,
    pub transform: Transform,
    pub printable: bool,
    pub leaves: Vec<Leaf>,
}

/// What the model files say, before either slicer's own files are read.
pub(crate) struct Built {
    pub meshes: Vec<Mesh>,
    /// In the order of the build items.
    pub placed: Vec<Placed>,
    /// What wrote the main model, as its metadata says.
    pub application: Option<String>,
}

const RELATIONSHIPS: &str = "_rels/.rels";
const MAIN_MODEL: &str = "3D/3dmodel.model";

/// The name of the archive's main model: what `_rels/.rels` says, or where
/// both slicers put it.
fn main_model(archive: &mut Archive) -> Result<String, Error> {
    let Some(bytes) = archive.file(RELATIONSHIPS)? else {
        return Ok(MAIN_MODEL.to_owned());
    };
    let mut target = None;
    xml::walk(RELATIONSHIPS, &bytes, |node| {
        if let xml::Node::Open { name: "Relationship", attributes } = node
            && attributes.get("Type").is_some_and(|t| t.ends_with("/3dmodel"))
            && target.is_none()
        {
            target = attributes.get("Target").map(|t| t.trim_start_matches('/').to_owned());
        }
    })?;
    Ok(target.unwrap_or_else(|| MAIN_MODEL.to_owned()))
}

/// How deep objects may be made of objects. No file seen goes past two.
const DEEPEST: usize = 16;

fn build(archive: &mut Archive) -> Result<Built, Error> {
    let main = main_model(archive)?;
    // Every model file the main one reaches, by name.
    let mut files: HashMap<String, ModelFile> = HashMap::new();
    let mut wanted = vec![main.clone()];
    while let Some(name) = wanted.pop() {
        if files.contains_key(&name) {
            continue;
        }
        let file = model::parse(&name, &archive.needed(&name)?)?;
        for object in file.objects.values() {
            if let Object::Components(components) = object {
                wanted.extend(components.iter().filter_map(|c| c.path.clone()));
            }
        }
        files.insert(name, file);
    }

    // Each build item's meshes, the meshes numbered as they are first met.
    let mut numbered: HashMap<(String, u32), usize> = HashMap::new();
    let mut order: Vec<(String, usize)> = Vec::new();
    let mut placed = Vec::new();
    for item in &files[&main].items {
        let mut leaves = Vec::new();
        let mut meet = |file: &str, object: u32, slot: usize, transform: Transform| {
            let mesh = *numbered.entry((file.to_owned(), object)).or_insert_with(|| {
                order.push((file.to_owned(), slot));
                order.len() - 1
            });
            leaves.push(Leaf { mesh, object, transform });
        };
        descend(&files, &main, item.object, Transform::IDENTITY, 0, &mut meet)?;
        placed.push(Placed { object: item.object, transform: item.transform, printable: item.printable, leaves });
    }

    let meshes = order
        .into_iter()
        .map(|(file, slot)| files.get_mut(&file).and_then(|f| f.meshes[slot].take()).expect("each mesh is numbered once"))
        .collect();
    let application = files.get_mut(&main).and_then(|f| f.application.take());
    Ok(Built { meshes, placed, application })
}

/// Follows an object down to its meshes, telling `meet` of each with the
/// transform that takes it to the frame of the object first asked for.
fn descend(
    files: &HashMap<String, ModelFile>,
    file: &str,
    object: u32,
    transform: Transform,
    depth: usize,
    meet: &mut impl FnMut(&str, u32, usize, Transform),
) -> Result<(), Error> {
    let bad = |what: String| Error::Bad { file: file.to_owned(), what };
    if depth > DEEPEST {
        return Err(bad(format!("has objects made of objects more than {DEEPEST} deep, object {object} among them")));
    }
    let found = files.get(file).and_then(|f| f.objects.get(&object));
    match found.ok_or_else(|| bad(format!("has no object {object}, which the model uses")))? {
        Object::Mesh(slot) => meet(file, object, *slot, transform),
        Object::Components(components) => {
            for component in components {
                let within = component.path.as_deref().unwrap_or(file);
                descend(files, within, component.object, component.transform.then(&transform), depth + 1, meet)?;
            }
        }
    }
    Ok(())
}
