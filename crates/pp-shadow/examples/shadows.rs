//! Draws a project's shadows and says what they cost:
//! `cargo run -p pp-shadow --release --example shadows -- file.3mf [out.svg]`.
//!
//! The picture has every bed with the shadows on it: the true shadow
//! filled, and over it the outline at each tolerance tried.

use std::fmt::Write;
use std::time::Instant;

use pp_shadow::{Options, area, boundaries, shadow};

const TOLERANCES: [f64; 4] = [0.01, 0.05, 0.1, 0.2];
const COLOURS: [&str; 4] = ["#1a7f37", "#0969da", "#bf8700", "#cf222e"];

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a 3MF file");
    let out = args.next();
    let project = pp_3mf::read(&std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap_or_else(|e| panic!("{path}: {e}"));

    println!("{path}");
    for (p, part) in project.parts().iter().enumerate() {
        let instance = &project.instances[part.instances[0]];
        let triangles: usize = instance.printed().map(|v| v.triangles.len()).sum();
        let start = Instant::now();
        let pieces = boundaries(instance, &project.meshes);
        let took = start.elapsed();
        let points: usize = pieces.iter().map(Vec::len).sum();
        let true_area: f64 = pieces.iter().map(|piece| area(piece)).sum();
        println!("  part {p} \"{}\": {triangles} triangles unioned in {took:.0?}; {} piece(s), {points} points, {true_area:.1} mm2", instance.name, pieces.len());
        for tolerance in TOLERANCES {
            let start = Instant::now();
            let Some(simple) = shadow(instance, &project.meshes, &Options { tolerance_mm: tolerance }) else { continue };
            let whole = start.elapsed();
            let grown = area(&simple.outline) - true_area;
            println!("    at {tolerance} mm: {} points, {grown:.2} mm2 larger ({:.3}%), {whole:.0?} in all", simple.outline.len(), 100.0 * grown / true_area);
        }
    }

    let Some(out) = out else { return };
    let size = project.bed.size();
    let (low, _) = project.bed.bounds();
    let mut min = [f64::MAX; 2];
    let mut max = [f64::MIN; 2];
    for bed in &project.beds {
        for i in 0..2 {
            min[i] = min[i].min(bed.origin[i] + low[i]);
            max[i] = max[i].max(bed.origin[i] + low[i] + size[i]);
        }
    }
    // SVG runs down the page, the bed up: y is turned over.
    let path_of = |points: &[[f64; 2]]| {
        let mut d = String::new();
        for (i, p) in points.iter().enumerate() {
            write!(d, "{}{:.4},{:.4} ", if i == 0 { "M" } else { "L" }, p[0], -p[1]).unwrap();
        }
        d + "Z"
    };
    let mut svg = String::new();
    writeln!(svg, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}">"#, min[0] - 10.0, -max[1] - 10.0, max[0] - min[0] + 20.0, max[1] - min[1] + 20.0).unwrap();
    for bed in &project.beds {
        writeln!(svg, r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#f6f8fa" stroke="#8c959f" stroke-width="0.5"/>"##, bed.origin[0] + low[0], -(bed.origin[1] + low[1] + size[1]), size[0], size[1]).unwrap();
    }
    for instance in &project.instances {
        for piece in boundaries(instance, &project.meshes) {
            writeln!(svg, r##"<path d="{}" fill="#d0d7de"/>"##, path_of(&piece)).unwrap();
        }
        for (tolerance, colour) in TOLERANCES.iter().zip(COLOURS).rev() {
            if let Some(simple) = shadow(instance, &project.meshes, &Options { tolerance_mm: *tolerance }) {
                writeln!(svg, r#"<path d="{}" fill="none" stroke="{colour}" stroke-width="0.05"/>"#, path_of(&simple.outline)).unwrap();
            }
        }
    }
    svg.push_str("</svg>\n");
    std::fs::write(&out, svg).unwrap_or_else(|e| panic!("{out}: {e}"));
    println!("  drawn to {out}");
}
