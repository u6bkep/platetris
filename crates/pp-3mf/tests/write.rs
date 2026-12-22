//! Projects written with other instances on a bed, and read again. The
//! samples are in `print-packer/examples/`, beside the repository; a
//! sample that is not there skips its test.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use pp_3mf::{Error, Rewrite, read, write};
use pp_model::{Project, Replica, Transform};

fn sample(name: &str) -> Option<(Vec<u8>, Project)> {
    let path = format!("{}/../../../examples/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read(&path) {
        Ok(bytes) => {
            let project = read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            Some((bytes, project))
        }
        Err(_) => {
            eprintln!("skipped: no {path}");
            None
        }
    }
}

/// `copies` of every printed instance on a bed, each a step further along x.
fn copies(project: &Project, bed: usize, copies: usize) -> Rewrite {
    let replicas = project.beds[bed]
        .instances
        .iter()
        .filter(|&&i| project.instances[i].printable)
        .flat_map(|&of| (0..copies).map(move |n| Replica { of, transform: project.instances[of].transform.then(&Transform::moved([1.5 * n as f64, 0.0, 0.0])) }))
        .collect();
    Rewrite { bed, replicas }
}

/// A bed's set as (part, count), and every instance's transform on it,
/// sorted so that two projects' can be compared.
fn on_bed(project: &Project, bed: usize) -> (Vec<(usize, usize)>, Vec<[i64; 12]>) {
    let mut transforms: Vec<[i64; 12]> = project.beds[bed]
        .instances
        .iter()
        .map(|&i| {
            let t = &project.instances[i].transform;
            let numbers: Vec<i64> = t.linear.iter().flatten().chain(&t.translation).map(|x| (x * 1e6).round() as i64).collect();
            numbers.try_into().unwrap()
        })
        .collect();
    transforms.sort();
    (project.set(bed, &project.parts()), transforms)
}

/// The archive's entries, unpacked, by name and in order.
fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().unwrap().into_owned(), data)
        })
        .collect()
}

#[test]
fn a_bed_written_as_it_is_reads_as_it_was() {
    for name in ["oven display mounts.3mf", "paper_slicer_v2d_body_bambu.3mf"] {
        let Some((bytes, project)) = sample(name) else { continue };
        let rewrites: Vec<Rewrite> = (0..project.beds.len()).map(|bed| copies(&project, bed, 1)).collect();
        let again = read(&write(&bytes, &project, &rewrites).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(again.instances.len(), project.instances.len(), "{name}");
        assert_eq!(again.parts().len(), project.parts().len(), "{name}");
        for bed in 0..project.beds.len() {
            assert_eq!(on_bed(&again, bed), on_bed(&project, bed), "{name}, bed {bed}");
        }
    }
}

#[test]
fn prusaslicers_bed_holds_the_copies_it_was_given() {
    let Some((bytes, project)) = sample("oven display mounts.3mf") else { return };
    // Bed 1 has three crosses and a plate: three of each, and bed 3's
    // three crosses twice.
    let written = write(&bytes, &project, &[copies(&project, 1, 3), copies(&project, 3, 2)]).unwrap();
    let again = read(&written).unwrap();
    assert_eq!(again.instances.len(), 15 + 8 + 3);
    assert_eq!(again.parts().len(), 2);
    assert_eq!(again.beds.len(), 4);
    let sets: Vec<Vec<(usize, usize)>> = (0..4).map(|bed| again.set(bed, &again.parts())).collect();
    assert_eq!(sets, vec![vec![(0, 3), (1, 1)], vec![(0, 9), (1, 3)], vec![(0, 3), (1, 1)], vec![(0, 6)]]);
    // The beds not named are as they were.
    for bed in [0, 2] {
        assert_eq!(on_bed(&again, bed), on_bed(&project, bed), "bed {bed}");
    }
    // Every copy is where it was put.
    let expected = copies(&project, 1, 3);
    let (_, lying) = on_bed(&again, 1);
    for replica in &expected.replicas {
        let t = &replica.transform;
        let wanted: Vec<i64> = t.linear.iter().flatten().chain(&t.translation).map(|x| (x * 1e6).round() as i64).collect();
        assert!(lying.iter().any(|have| have[..] == wanted[..]), "no instance at {t:?}");
    }
    // The meshes are the same meshes.
    assert_eq!(again.meshes.len(), project.meshes.len());
    for (a, b) in again.meshes.iter().zip(&project.meshes) {
        assert_eq!((a.vertices.len(), a.triangles.len()), (b.vertices.len(), b.triangles.len()));
    }
}

#[test]
fn bambu_studios_plate_holds_the_copies_it_was_given() {
    let Some((bytes, project)) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    // Plate 2 has a body and a cover: four of each.
    let written = write(&bytes, &project, &[copies(&project, 1, 4)]).unwrap();
    let again = read(&written).unwrap();
    assert_eq!(again.instances.len(), project.instances.len() + 6);
    assert_eq!(again.parts().len(), 2);
    let sets: Vec<Vec<(usize, usize)>> = (0..2).map(|bed| again.set(bed, &again.parts())).collect();
    assert_eq!(sets, vec![vec![(0, 4), (1, 4)], vec![(0, 4), (1, 4)]]);
    assert_eq!(on_bed(&again, 0), on_bed(&project, 0));
    // Each copy has its source's name.
    let names = |project: &Project, bed: usize| -> BTreeMap<String, usize> {
        let mut names = BTreeMap::new();
        for &i in &project.beds[bed].instances {
            *names.entry(project.instances[i].name.clone()).or_insert(0) += 1;
        }
        names
    };
    assert_eq!(names(&again, 1), names(&project, 1).into_iter().map(|(name, count)| (name, count * 4)).collect());
}

#[test]
fn what_is_not_about_instances_is_copied_as_it_is() {
    for (name, bed, changed, dropped) in [
        ("oven display mounts.3mf", 3, vec!["3D/3dmodel.model", "Metadata/Slic3r_PE_model.config"], vec![]),
        ("paper_slicer_v2d_body_bambu.3mf", 0, vec!["3D/3dmodel.model", "Metadata/model_settings.config"], vec!["Metadata/plate_1.json"]),
    ] {
        let Some((bytes, project)) = sample(name) else { continue };
        let written = write(&bytes, &project, &[copies(&project, bed, 2)]).unwrap();
        let (before, after) = (entries(&bytes), entries(&written));
        let kept: Vec<&(String, Vec<u8>)> = before.iter().filter(|(entry, _)| !dropped.contains(&entry.as_str())).collect();
        assert_eq!(after.iter().map(|(entry, _)| entry).collect::<Vec<_>>(), kept.iter().map(|(entry, _)| entry).collect::<Vec<_>>(), "{name}");
        for ((entry, now), (_, was)) in after.iter().zip(kept) {
            assert_eq!(now != was, changed.contains(&entry.as_str()), "{name}: {entry}");
        }
    }
}

#[test]
fn what_cannot_be_written_is_refused() {
    let Some((bytes, project)) = sample("oven display mounts.3mf") else { return };
    let refused = |beds: &[Rewrite]| matches!(write(&bytes, &project, beds), Err(Error::CannotWrite(_)));
    let good = copies(&project, 1, 2);
    assert!(!refused(std::slice::from_ref(&good)));
    // No such bed; a bed twice; a copy of another bed's instance; an
    // instance of the bed with no copy; a copy placed nowhere.
    assert!(refused(&[Rewrite { bed: 9, replicas: Vec::new() }]));
    assert!(refused(&[good.clone(), good.clone()]));
    let other = project.beds[0].instances[0];
    assert!(refused(&[Rewrite { bed: 1, replicas: [good.replicas.clone(), vec![Replica { of: other, transform: Transform::IDENTITY }]].concat() }]));
    assert!(refused(&[Rewrite { bed: 1, replicas: good.replicas[2..].to_vec() }]));
    let mut nowhere = good.clone();
    nowhere.replicas[0].transform.translation[0] = f64::NAN;
    assert!(refused(&[nowhere]));
    // Another project's bytes.
    if let Some((others, _)) = sample("paper_slicer_v2d_body.3mf") {
        assert!(matches!(write(&others, &project, &[good]), Err(Error::CannotWrite(_))));
    }
}

/// A PrusaSlicer project made here: one part, a tetrahedron 10 mm across,
/// with four instances on a bed of 100 mm. The second is not to be
/// printed, and the fourth lies off every bed.
fn small_project() -> Vec<u8> {
    small_project_with(|model| model)
}

/// [`small_project`], its model's text changed first.
fn small_project_with(change: impl Fn(String) -> String) -> Vec<u8> {
    use std::io::Write;
    let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">
 <metadata name="Application">PrusaSlicer-2.9.7</metadata>
 <resources>
  <object id="1" type="model">
   <mesh>
    <vertices>
     <vertex x="0" y="0" z="0"/>
     <vertex x="10" y="0" z="0"/>
     <vertex x="0" y="10" z="0"/>
     <vertex x="0" y="0" z="10"/>
    </vertices>
    <triangles>
     <triangle v1="0" v2="2" v3="1"/>
     <triangle v1="0" v2="1" v3="3"/>
     <triangle v1="1" v2="2" v3="3"/>
     <triangle v1="2" v2="0" v3="3"/>
    </triangles>
   </mesh>
  </object>
  <object id="2" type="model">
   <components>
    <component objectid="1"/>
   </components>
  </object>
  <object id="3" type="model">
   <components>
    <component objectid="1"/>
   </components>
  </object>
  <object id="7" type="model">
   <components>
    <component objectid="1"/>
   </components>
  </object>
 </resources>
 <build>
  <item objectid="1" transform="1 0 0 0 1 0 0 0 1 10 10 0" printable="1"/>
  <item objectid="2" transform="1 0 0 0 1 0 0 0 1 30 10 0" printable="0"/>
  <item objectid="3" transform="1 0 0 0 1 0 0 0 1 50 10 0" printable="1"/>
  <item objectid="7" transform="1 0 0 0 1 0 0 0 1 -50 10 0" printable="1"/>
 </build>
</model>
"#;
    let config = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
 <object id="1" instances_count="4">
  <metadata type="object" key="name" value="a tetrahedron"/>
  <volume firstid="0" lastid="3">
   <metadata type="volume" key="volume_type" value="ModelPart"/>
  </volume>
 </object>
</config>
"#;
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let model = change(model.to_owned());
    for (name, text) in [("3D/3dmodel.model", model.as_str()), ("Metadata/Slic3r_PE.config", "; bed_shape = 0x0,100x0,100x100,0x100\n; nozzle_diameter = 0.4\n"), ("Metadata/Slic3r_PE_model.config", config)] {
        archive.start_file(name, options).unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn instances_not_printed_and_off_the_bed_stay_as_they_are() {
    let bytes = small_project();
    let project = read(&bytes).unwrap();
    assert_eq!(project.instances.iter().map(|i| (i.printable, i.bed)).collect::<Vec<_>>(), vec![(true, Some(0)), (false, Some(0)), (true, Some(0)), (true, None)]);

    // Two copies of each of the bed's two printed instances.
    let at = |x: f64, y: f64| Transform::moved([x, y, 0.0]);
    let replicas = vec![Replica { of: 0, transform: at(10.0, 40.0) }, Replica { of: 2, transform: at(30.0, 40.0) }, Replica { of: 0, transform: at(50.0, 40.0) }, Replica { of: 2, transform: at(70.0, 40.0) }];
    let written = write(&bytes, &project, &[Rewrite { bed: 0, replicas }]).unwrap();
    let again = read(&written).unwrap();
    let mut lying: Vec<(bool, Option<usize>, [i64; 2])> = again.instances.iter().map(|i| (i.printable, i.bed, [i.transform.translation[0] as i64, i.transform.translation[1] as i64])).collect();
    lying.sort();
    assert_eq!(lying, vec![(false, Some(0), [30, 10]), (true, None, [-50, 10]), (true, Some(0), [10, 40]), (true, Some(0), [30, 40]), (true, Some(0), [50, 40]), (true, Some(0), [70, 40])]);

    // The file says what the slicer would have written: the part's count,
    // and an object for every instance after the first.
    let files = entries(&written);
    let text = |name: &str| String::from_utf8(files.iter().find(|(entry, _)| entry == name).unwrap().1.clone()).unwrap();
    assert!(text("Metadata/Slic3r_PE_model.config").contains(r#"<object id="1" instances_count="6">"#));
    let model = text("3D/3dmodel.model");
    assert_eq!(model.matches("<component objectid=\"1\"/>").count(), 5);
    assert_eq!(model.matches("<item ").count(), 6);
    assert_eq!(model.matches("<mesh>").count(), 1);
    // The one not printed keeps its word.
    assert!(model.contains(r#"transform="1 0 0 0 1 0 0 0 1 30 10 0" printable="0"/>"#), "{model}");
}

/// Two copies of each of the small project's two printed instances.
fn doubled() -> Rewrite {
    let at = |x: f64, y: f64| Transform::moved([x, y, 0.0]);
    Rewrite { bed: 0, replicas: vec![Replica { of: 0, transform: at(10.0, 40.0) }, Replica { of: 2, transform: at(30.0, 40.0) }, Replica { of: 0, transform: at(50.0, 40.0) }, Replica { of: 2, transform: at(70.0, 40.0) }] }
}

fn model_of(archive: &[u8]) -> String {
    String::from_utf8(entries(archive).into_iter().find(|(entry, _)| entry == "3D/3dmodel.model").unwrap().1).unwrap()
}

/// Where the small project's printed instances lie on its bed, sorted.
fn lying(archive: &[u8]) -> Vec<[i64; 2]> {
    let project = read(archive).unwrap();
    let mut lying: Vec<[i64; 2]> = project.instances.iter().filter(|i| i.printable && i.bed == Some(0)).map(|i| [i.transform.translation[0] as i64, i.transform.translation[1] as i64]).collect();
    lying.sort();
    lying
}

#[test]
fn asked_for_nothing_it_gives_the_bytes_back() {
    let bytes = small_project();
    assert!(write(&bytes, &read(&bytes).unwrap(), &[]).unwrap() == bytes);
}

/// What a reviewer's hand-made files broke in the first writer
/// (2026-12-22): it put new elements at the start of a closing tag's
/// line, and wrote a changed part's build items all over again.
#[test]
fn a_file_laid_out_another_way_is_written_as_well() {
    let on_one_line = |model: String| model.replace('\n', "");
    let closing_tags_share_lines = |model: String| model.replace("  </object>\n </resources>", "  </object></resources>").replace("printable=\"1\"/>\n </build>", "printable=\"1\"/></build>");
    let items_with_closing_tags = |model: String| model.replace("printable=\"1\"/>", "printable=\"1\"><!-- kept --></item>");
    let windows_lines = |model: String| model.replace('\n', "\r\n");
    let changes: [(&str, &dyn Fn(String) -> String); 4] = [("on one line", &on_one_line), ("closing tags share lines", &closing_tags_share_lines), ("items with closing tags", &items_with_closing_tags), ("windows lines", &windows_lines)];
    for (name, change) in changes {
        let bytes = small_project_with(change);
        let written = write(&bytes, &read(&bytes).unwrap(), &[doubled()]).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(lying(&written), vec![[10, 40], [30, 40], [50, 40], [70, 40]], "{name}");
        // Well formed: every element that opens closes.
        let model = model_of(&written);
        for element in ["object", "components", "item", "build", "resources", "model"] {
            let opened = model.matches(&format!("<{element} ")).count() + model.matches(&format!("<{element}>")).count();
            let closed = model.matches(&format!("</{element}>")).count() + model.split(&format!("<{element} ")).skip(1).filter(|rest| rest.split('>').next().unwrap().ends_with('/')).count();
            assert_eq!(opened, closed, "{name}: {element} in {model}");
        }
        assert_eq!(model.matches("<!-- kept -->").count(), if name == "items with closing tags" { 5 } else { 0 }, "{name}");
    }
}

#[test]
fn what_the_tool_does_not_know_is_left_where_it_was() {
    // A comment and a stranger between build items, an attribute of an
    // item that is kept, and one of an item that is moved.
    let bytes = small_project_with(|model| {
        model
            .replace("  <item objectid=\"2\"", "  <!-- between items -->\n  <stranger a='1'/>\n  <item partnumber=\"kept\" objectid=\"2\"")
            .replace("  <item objectid=\"3\"", "  <item partnumber='moved' objectid=\"3\"")
            .replace("  <object id=\"2\" type=\"model\">", "  <object id=\"2\" type=\"model\" name=\"second\"><!-- in an instance -->")
    });
    let before = model_of(&bytes);
    let written = write(&bytes, &read(&bytes).unwrap(), &[doubled()]).unwrap();
    let after = model_of(&written);
    assert_eq!(lying(&written), vec![[10, 40], [30, 40], [50, 40], [70, 40]]);
    for kept in ["<!-- between items -->\n  <stranger a='1'/>\n  <item partnumber=\"kept\" objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 30 10 0\" printable=\"0\"/>", "<object id=\"2\" type=\"model\" name=\"second\"><!-- in an instance -->", "<item partnumber='moved' objectid=\"3\" transform=\"1 0 0 0 1 0 0 0 1 30 40 0\" printable=\"1\"/>"] {
        assert!(after.contains(kept), "{kept} is not in {after}");
    }
    // Up to where the resources close, where the new objects go, nothing
    // has changed at all.
    let unchanged = before.find(" </resources>").unwrap();
    assert_eq!(after[..unchanged], before[..unchanged]);
}

#[test]
fn a_new_object_takes_no_id_the_file_has() {
    // Another resource has the next id, and the ids are one set.
    let bytes = small_project_with(|model| model.replace(" <resources>\n", " <resources>\n  <basematerials id=\"8\"><base name=\"a\" displaycolor=\"#FFFFFF\"/></basematerials>\n"));
    let model = model_of(&write(&bytes, &read(&bytes).unwrap(), &[doubled()]).unwrap());
    assert!(model.contains("<object id=\"9\" type=\"model\">") && model.contains("<object id=\"10\" type=\"model\">"), "{model}");
    assert!(!model.contains("<object id=\"8\""), "{model}");

    // With no id left above the greatest, it says so.
    let bytes = small_project_with(|model| model.replace("id=\"7\"", "id=\"4294967295\"").replace("objectid=\"7\"", "objectid=\"4294967295\""));
    assert!(matches!(write(&bytes, &read(&bytes).unwrap(), &[doubled()]), Err(Error::CannotWrite(_))));
}

#[test]
fn a_build_item_inside_another_is_refused() {
    let bytes = small_project_with(|model| model.replace("<item objectid=\"3\" transform=\"1 0 0 0 1 0 0 0 1 50 10 0\" printable=\"1\"/>", "<item objectid=\"3\" transform=\"1 0 0 0 1 0 0 0 1 50 10 0\" printable=\"1\"><item objectid=\"3\"/></item>"));
    if let Ok(project) = read(&bytes) {
        assert!(write(&bytes, &project, &[Rewrite { bed: 0, replicas: Vec::new() }]).is_err() || project.instances.len() != 4);
    }
}
