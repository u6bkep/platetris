//! Says what a project holds: `cargo run -p pp-3mf --release --example describe -- file.3mf`.

use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let start = Instant::now();
        let project = match pp_3mf::read(&bytes) {
            Ok(project) => project,
            Err(e) => {
                println!("{path}\n  {e}\n");
                continue;
            }
        };
        let took = start.elapsed();
        let size = project.bed.size();
        println!("{path}");
        println!("  {:?}, bed {} x {}{}, read in {took:.0?}", project.slicer, size[0], size[1], if project.bed.is_rectangle() { "" } else { " (not a rectangle)" });
        println!("  {:?}", project.settings);
        let parts = project.parts();
        for (p, part) in parts.iter().enumerate() {
            let first = &project.instances[part.instances[0]];
            let triangles: usize = first.printed().map(|v| v.triangles.len()).sum();
            let (low, high) = first.bounds(&project.meshes).expect("a part is printed");
            println!(
                "  part {p}: \"{}\", {triangles} triangles, {:.1} x {:.1} x {:.1} as placed, {} instances",
                first.name,
                high[0] - low[0],
                high[1] - low[1],
                high[2] - low[2],
                part.instances.len()
            );
        }
        for (b, bed) in project.beds.iter().enumerate() {
            let set: Vec<String> = project.set(b, &parts).iter().map(|(p, n)| format!("{n} of part {p}")).collect();
            let how = if bed.sequential { ", printed one object at a time" } else { "" };
            println!("  bed {b} at ({}, {}): {}{how}", bed.origin[0], bed.origin[1], if set.is_empty() { "empty".into() } else { set.join(", ") });
        }
        let off = project.instances.iter().filter(|i| i.bed.is_none()).count();
        if off > 0 {
            println!("  {off} instances on no bed");
        }
        println!();
    }
}
