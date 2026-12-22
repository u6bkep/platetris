//! A 3MF model file (`3D/3dmodel.model`, and the files Bambu Studio keeps
//! its meshes in): its objects and build items, as written.

use std::collections::HashMap;

use pt_model::{Mesh, Transform};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::Error;

/// An object of a model file: a mesh of its own, or other objects placed.
pub(crate) enum Object {
    /// Index into [`ModelFile::meshes`].
    Mesh(usize),
    Components(Vec<Component>),
}

pub(crate) struct Component {
    /// The model file the object is in, when it is not this one (3MF's
    /// production extension), without its leading slash.
    pub path: Option<String>,
    pub object: u32,
    pub transform: Transform,
}

pub(crate) struct Item {
    pub object: u32,
    pub transform: Transform,
    pub printable: bool,
}

#[derive(Default)]
pub(crate) struct ModelFile {
    pub objects: HashMap<u32, Object>,
    /// Taken from here as they are moved into the project.
    pub meshes: Vec<Option<Mesh>>,
    pub items: Vec<Item>,
    /// The model's `Application` metadata: what wrote it, and its version
    /// (`PrusaSlicer-2.9.7`).
    pub application: Option<String>,
}

/// Reads a model file. `file` is its name in the archive, for errors.
pub(crate) fn parse(file: &str, bytes: &[u8]) -> Result<ModelFile, Error> {
    let bad = |what: String| Error::Bad { file: file.to_owned(), what };
    let mut reader = Reader::from_reader(bytes);
    let mut model = ModelFile::default();
    // The object being read: its id, and its mesh or components so far.
    let mut object: Option<u32> = None;
    let mut mesh: Option<Mesh> = None;
    let mut components: Option<Vec<Component>> = None;
    // Within the `Application` metadata, whose text is wanted.
    let mut in_application = false;

    loop {
        let event = reader.read_event().map_err(|e| bad(format!("is not XML that can be read: {e}")))?;
        match event {
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                "model" => {
                    if let Some(unit) = attribute(&e, "unit").filter(|unit| unit != "millimeter") {
                        return Err(Error::Unit(unit));
                    }
                }
                "object" => {
                    let id = attribute(&e, "id").and_then(|id| id.parse().ok());
                    object = Some(id.ok_or_else(|| bad("has an object with no id".into()))?);
                }
                "metadata" => in_application = object.is_none() && attribute(&e, "name").as_deref() == Some("Application"),
                "mesh" => mesh = Some(Mesh::default()),
                "vertex" => {
                    let mesh = mesh.as_mut().ok_or_else(|| bad("has a vertex outside a mesh".into()))?;
                    mesh.vertices.push(vertex(&e).ok_or_else(|| bad("has a vertex that is not three numbers".into()))?);
                }
                "triangle" => {
                    let mesh = mesh.as_mut().ok_or_else(|| bad("has a triangle outside a mesh".into()))?;
                    mesh.triangles.push(triangle(&e).ok_or_else(|| bad("has a triangle that is not three vertices".into()))?);
                }
                "components" => components = Some(Vec::new()),
                "component" => {
                    let list = components.as_mut().ok_or_else(|| bad("has a component outside an object".into()))?;
                    let object = attribute(&e, "objectid").and_then(|id| id.parse().ok());
                    list.push(Component {
                        path: path(&e),
                        object: object.ok_or_else(|| bad("has a component that names no object".into()))?,
                        transform: transform(&e).map_err(&bad)?,
                    });
                }
                "item" => {
                    let object = attribute(&e, "objectid").and_then(|id| id.parse().ok());
                    model.items.push(Item {
                        object: object.ok_or_else(|| bad("has a build item that names no object".into()))?,
                        transform: transform(&e).map_err(&bad)?,
                        printable: attribute(&e, "printable").is_none_or(|p| p != "0"),
                    });
                }
                _ => {}
            },
            Event::Text(e) if in_application => model.application = Some(e.xml10_content().trim().to_owned()),
            Event::End(e) => {
                in_application = false;
                if e.name().as_ref() == "object" {
                    let id = object.take().ok_or_else(|| bad("closes an object it did not open".into()))?;
                    let read = match (mesh.take(), components.take()) {
                        (Some(mesh), _) => {
                            let count = mesh.vertices.len() as u32;
                            if mesh.triangles.iter().flatten().any(|&v| v >= count) {
                                return Err(bad(format!("has a triangle of object {id} that names a vertex the object lacks")));
                            }
                            model.meshes.push(Some(mesh));
                            Object::Mesh(model.meshes.len() - 1)
                        }
                        (None, Some(components)) => Object::Components(components),
                        (None, None) => Object::Components(Vec::new()),
                    };
                    model.objects.insert(id, read);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(model)
}

/// An attribute's value, by its whole name.
pub(crate) fn attribute(e: &BytesStart, name: &str) -> Option<String> {
    let mut attributes = e.attributes();
    attributes.with_checks(false);
    attributes
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))
}

/// A component's `path`, whatever prefix the file gives the production
/// extension (`p:path` in every file seen).
fn path(e: &BytesStart) -> Option<String> {
    let mut attributes = e.attributes();
    attributes.with_checks(false);
    let value = attributes
        .flatten()
        .find(|a| a.key.local_name().as_ref() == "path")
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))?;
    Some(value.trim_start_matches('/').to_owned())
}

/// Three attributes of an element, each parsed, without allocating: a mesh
/// has hundreds of thousands of these.
fn three<T: std::str::FromStr>(e: &BytesStart, names: [&str; 3]) -> Option<[T; 3]> {
    let mut out: [Option<T>; 3] = [None, None, None];
    let mut attributes = e.attributes();
    attributes.with_checks(false);
    for a in attributes.flatten() {
        if let Some(i) = names.iter().position(|name| a.key.as_ref() == *name) {
            out[i] = a.value.trim().parse().ok();
        }
    }
    let [a, b, c] = out;
    Some([a?, b?, c?])
}

/// "nan" and "inf" are read as numbers, and so is one too great to hold;
/// none of them is anywhere a vertex could be.
fn vertex(e: &BytesStart) -> Option<[f32; 3]> {
    three(e, ["x", "y", "z"]).filter(|v: &[f32; 3]| v.iter().all(|x| x.is_finite()))
}

fn triangle(e: &BytesStart) -> Option<[u32; 3]> {
    three(e, ["v1", "v2", "v3"])
}

/// An element's `transform`: twelve numbers, or none for no transform.
fn transform(e: &BytesStart) -> Result<Transform, String> {
    match attribute(e, "transform") {
        None => Ok(Transform::IDENTITY),
        Some(text) => parse_transform(&text).ok_or_else(|| format!("has a transform that is not twelve numbers: \"{text}\"")),
    }
}

pub(crate) fn parse_transform(text: &str) -> Option<Transform> {
    let numbers: Vec<f64> = text.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
    let n: [f64; 12] = numbers.try_into().ok()?;
    if !n.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some(Transform {
        linear: [[n[0], n[1], n[2]], [n[3], n[4], n[5]], [n[6], n[7], n[8]]],
        translation: [n[9], n[10], n[11]],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
 <metadata name="Title">a title</metadata>
 <metadata name="Application">PrusaSlicer-2.9.7</metadata>
 <metadata name="Designer"></metadata>
 <resources>
  <object id="1" type="model">
   <mesh>
    <vertices>
     <vertex x="0" y="0" z="0"/>
     <vertex x="1.5" y="0" z="0"/>
     <vertex x="0" y="-2e-1" z="0"/>
    </vertices>
    <triangles>
     <triangle v1="0" v2="1" v3="2"/>
    </triangles>
   </mesh>
  </object>
  <object id="2" type="model">
   <components>
    <component objectid="1"/>
    <component p:path="/3D/Objects/object_7.model" objectid="6" transform="1 0 0 0 1 0 0 0 1 4 5 6"/>
   </components>
  </object>
 </resources>
 <build>
  <item objectid="2" transform="0 1 0 -1 0 0 0 0 1 10 20 30" printable="1"/>
  <item objectid="1" printable="0"/>
 </build>
</model>"#;

    #[test]
    fn a_model_is_read() {
        let model = parse("3D/3dmodel.model", MODEL.as_bytes()).unwrap();
        let Object::Mesh(mesh) = model.objects[&1] else { panic!("object 1 is a mesh") };
        let mesh = model.meshes[mesh].as_ref().unwrap();
        assert_eq!(mesh.vertices, vec![[0.0, 0.0, 0.0], [1.5, 0.0, 0.0], [0.0, -0.2, 0.0]]);
        assert_eq!(mesh.triangles, vec![[0, 1, 2]]);

        let Object::Components(components) = &model.objects[&2] else { panic!("object 2 is components") };
        assert_eq!(components.len(), 2);
        assert_eq!((components[0].path.as_deref(), components[0].object), (None, 1));
        assert_eq!(components[0].transform, Transform::IDENTITY);
        assert_eq!((components[1].path.as_deref(), components[1].object), (Some("3D/Objects/object_7.model"), 6));
        assert_eq!(components[1].transform.translation, [4.0, 5.0, 6.0]);

        assert_eq!(model.items.len(), 2);
        assert_eq!(model.items[0].object, 2);
        assert_eq!(model.items[0].transform.linear[0], [0.0, 1.0, 0.0]);
        assert_eq!(model.items[0].transform.translation, [10.0, 20.0, 30.0]);
        assert!(model.items[0].printable);
        assert!(!model.items[1].printable);
        assert_eq!(model.application.as_deref(), Some("PrusaSlicer-2.9.7"));
    }

    #[test]
    fn another_unit_is_refused() {
        let inches = MODEL.replace("millimeter", "inch");
        assert!(matches!(parse("m", inches.as_bytes()), Err(Error::Unit(unit)) if unit == "inch"));
    }

    #[test]
    fn a_number_that_is_no_number_is_refused() {
        for nowhere in ["nan", "inf", "-inf", "1e39"] {
            let broken = MODEL.replacen(r#"x="0""#, &format!(r#"x="{nowhere}""#), 1);
            assert_ne!(broken, MODEL);
            assert!(matches!(parse("m", broken.as_bytes()), Err(Error::Bad { .. })), "{nowhere}");
        }
        assert!(parse_transform("1 0 0 0 1 0 0 0 1 10 20 0").is_some());
        assert!(parse_transform("1 0 0 0 1 0 0 0 1 NaN 20 0").is_none());
        assert!(parse_transform("1 0 0 0 1 0 0 0 1 10 1e999 0").is_none());
    }

    #[test]
    fn a_triangle_past_the_vertices_is_refused() {
        let broken = MODEL.replace(r#"v3="2""#, r#"v3="3""#);
        assert!(matches!(parse("m", broken.as_bytes()), Err(Error::Bad { .. })));
    }
}
