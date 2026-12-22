//! Meshes that undid the union before every point was put on a lattice
//! (`src/project.rs`), kept as they were found on 2026-12-22: the first by
//! a reviewer's search, the others by a search of meshes tipped all but on
//! edge. Each took seconds, or all the memory there was.
//!
//! A case is the instance's transform (nine numbers of its linear part, row
//! by row, then three of its translation) and then a triangle to a line:
//! three vertices of three numbers.

use std::sync::mpsc;
use std::time::Duration;

use pp_model::{Instance, Mesh, Transform, Volume, VolumeKind};
use pp_shadow::boundaries;

fn case(name: &str) -> (Instance, Mesh) {
    let path = format!("{}/tests/cases/{name}.case", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut lines = text.lines().filter(|line| !line.starts_with('#') && !line.trim().is_empty());
    let t: Vec<f64> = lines.next().expect("a transform").split_whitespace().map(|n| n.parse().unwrap()).collect();
    let mut mesh = Mesh::default();
    for line in lines {
        let n: Vec<f32> = line.split_whitespace().map(|n| n.parse().unwrap()).collect();
        let first = mesh.vertices.len() as u32;
        mesh.vertices.extend(n.chunks(3).map(|v| [v[0], v[1], v[2]]));
        mesh.triangles.push([first, first + 1, first + 2]);
    }
    let instance = Instance {
        name: name.to_owned(),
        volumes: vec![Volume { mesh: 0, triangles: 0..mesh.triangles.len(), transform: Transform::IDENTITY, kind: VolumeKind::Part }],
        transform: Transform { linear: [[t[0], t[1], t[2]], [t[3], t[4], t[5]], [t[6], t[7], t[8]]], translation: [t[9], t[10], t[11]] },
        printable: true,
        bed: None,
    };
    (instance, mesh)
}

/// How many pieces the case's shadow is in. Each takes under a tenth of a
/// millisecond optimised; the shadow is asked for on a thread of its own,
/// so that one that does not come fails the test and does not hang it.
fn pieces(name: &str) -> usize {
    let (instance, mesh) = case(name);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(boundaries(&instance, std::slice::from_ref(&mesh)).len()));
    receive.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| panic!("{name}: no shadow within 2 s"))
}

#[test]
fn a_sheet_on_edge_casts_nothing() {
    assert_eq!(pieces("sheet_on_edge"), 0);
}

#[test]
fn boxes_tipped_a_hair_from_square_cast_their_shadow() {
    assert!(pieces("boxes_tipped_1") >= 1);
    assert!(pieces("boxes_tipped_2") >= 1);
}
