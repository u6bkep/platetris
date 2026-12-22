//! Fills a project's beds and says how it went:
//! `cargo run -p pt-nest --release --example nest -- file.3mf [options]`.
//!
//! - `--bed N`: only that bed (the first is 0).
//! - `--spacing MM`, `--margin MM`: instead of what the project's settings offer.
//! - `--turns any|quarter|none`: `any` if not given.
//! - `--tolerance MM`: how far an outline may lie outside its shadow; 0.05 if not given.
//! - `--tries N`, `--time SECONDS`, `--seed N`: the search's.
//! - `--svg PREFIX`: draws each bed's best layout to `PREFIX-bedN.svg`.

use std::fmt::Write;
use std::time::{Duration, Instant};

use pt_nest::{Layout, Request, Turns, Watch, clearance, job, nest, offered};
use pt_shadow::Options;

struct Timed {
    start: Instant,
    found: Vec<(usize, Duration)>,
}

impl Watch for Timed {
    fn found(&mut self, layout: &Layout) {
        self.found.push((layout.sets, self.start.elapsed()));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a 3MF file");
    let (mut only, mut spacing, mut margin, mut turns, mut tolerance, mut tries, mut time, mut seed, mut svg) = (None, None, None, Turns::Any, 0.05, 10, None, 0, None);
    while let Some(flag) = args.next() {
        let value = args.next().unwrap_or_else(|| panic!("{flag} needs a value"));
        let number = || value.parse::<f64>().unwrap_or_else(|_| panic!("{flag} {value}: not a number"));
        match flag.as_str() {
            "--bed" => only = Some(number() as usize),
            "--spacing" => spacing = Some(number()),
            "--margin" => margin = Some(number()),
            "--turns" => {
                turns = match value.as_str() {
                    "any" => Turns::Any,
                    "quarter" => Turns::Quarter,
                    "none" => Turns::AsPlaced,
                    _ => panic!("--turns {value}: any, quarter or none"),
                }
            }
            "--tolerance" => tolerance = number(),
            "--tries" => tries = number() as usize,
            "--time" => time = Some(Duration::from_secs_f64(number())),
            "--seed" => seed = number() as u64,
            "--svg" => svg = Some(value),
            _ => panic!("{flag}: not an option"),
        }
    }

    let project = pt_3mf::read(&std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap_or_else(|e| panic!("{path}: {e}"));
    let offer = offered(&project.settings);
    let (spacing, margin) = (spacing.unwrap_or(offer.spacing_mm), margin.unwrap_or(offer.margin_mm));
    let size = project.bed.size();
    println!("{path}: bed {} x {}, spacing {spacing}, margin {margin}, {turns:?}, outlines within {tolerance} mm, {tries} tries", size[0], size[1]);

    for bed in 0..project.beds.len() {
        if only.is_some_and(|only| only != bed) {
            continue;
        }
        let start = Instant::now();
        let job = match job(&project, bed, spacing, margin, turns, &Options { tolerance_mm: tolerance }) {
            Ok(job) => job,
            Err(refused) => {
                println!("  bed {bed}: not nested: {refused}");
                continue;
            }
        };
        let request = Request { seed, tries, time, ..job.request };
        let set: Vec<String> = request.set.iter().map(|item| format!("{} of {} points", item.count, item.outline.len())).collect();
        println!("  bed {bed}: a set is {}; shadows took {:.0?}; {:?}", set.join(", "), start.elapsed(), job.notes);

        let mut watch = Timed { start: Instant::now(), found: Vec::new() };
        let outcome = match nest(&request, &mut watch) {
            Ok(outcome) => outcome,
            Err(err) => {
                println!("    failed: {err}");
                continue;
            }
        };
        let took = watch.start.elapsed();
        // When each count was reached: all of the last few, and some on the way.
        let shown: Vec<String> = watch.found.iter().filter(|(sets, _)| *sets + 5 > outcome.layout.sets || sets.is_power_of_two()).map(|(sets, at)| format!("{sets} at {at:.1?}")).collect();
        println!("    {}", shown.join(", "));
        let measured = clearance(&request, &outcome.layout);
        let covered: f64 = outcome.layout.placed.iter().map(|placed| pt_shadow::area(&request.set[placed.item].outline)).sum();
        println!(
            "    {} sets ({} copies, {:.1}% of the bed) in {took:.1?}, ended {:?}; nearest two {:.4} mm, nearest the edge {:.4} mm{}",
            outcome.layout.sets,
            outcome.layout.placed.len(),
            100.0 * covered / (size[0] * size[1]),
            outcome.ended,
            measured.between_mm,
            measured.edge_mm,
            if outcome.hulled.is_empty() { String::new() } else { format!("; given as hulls: {:?}", outcome.hulled) }
        );

        if let Some(prefix) = &svg {
            let out = format!("{prefix}-bed{bed}.svg");
            std::fs::write(&out, drawn(&request, &outcome.layout)).unwrap_or_else(|e| panic!("{out}: {e}"));
            println!("    drawn to {out}");
        }
    }
}

const COLOURS: [&str; 6] = ["#0969da", "#bf8700", "#1a7f37", "#cf222e", "#8250df", "#57606a"];

fn drawn(request: &Request, layout: &Layout) -> String {
    let (low, high) = request.bed;
    let mut svg = String::new();
    // SVG runs down the page, the bed up: y is turned over.
    writeln!(svg, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}">"#, low[0] - 5.0, -high[1] - 5.0, high[0] - low[0] + 10.0, high[1] - low[1] + 10.0).unwrap();
    writeln!(svg, r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#f6f8fa" stroke="#8c959f" stroke-width="0.5"/>"##, low[0], -high[1], high[0] - low[0], high[1] - low[1]).unwrap();
    for placed in &layout.placed {
        let mut d = String::new();
        for (i, &p) in request.set[placed.item].outline.iter().enumerate() {
            let p = placed.apply(p);
            write!(d, "{}{:.3},{:.3} ", if i == 0 { "M" } else { "L" }, p[0], -p[1]).unwrap();
        }
        let colour = COLOURS[placed.item % COLOURS.len()];
        writeln!(svg, r#"<path d="{d}Z" fill="{colour}" fill-opacity="0.35" stroke="{colour}" stroke-width="0.2"/>"#).unwrap();
    }
    svg.push_str("</svg>\n");
    svg
}
