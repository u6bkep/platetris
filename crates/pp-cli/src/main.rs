//! `print-packer in.3mf -o out.3mf`: every bed of a slicer's project
//! filled with as many sets of what is on it as fit (`docs/design.md`).

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use pp_3mf::Rewrite;
use pp_nest::{Ended, Layout, Note, Request, Turns, Watch, job, nest, offered};
use pp_shadow::Options;

/// Says a line, to whoever is still listening: with its output piped to
/// a reader that has gone, there is no one to tell, and nothing to stop for.
macro_rules! say {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

/// The same, of what went wrong.
macro_rules! complain {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

const USAGE: &str = "\
print-packer IN.3mf -o OUT.3mf [options]

Fills each bed of a PrusaSlicer, Bambu Studio or OrcaSlicer project with as
many sets of the parts on it as fit, and writes the project with them.

  -o, --output FILE   where to write; nothing is written without it
  --bed N             only this bed, the first being 1; may be given again
  --spacing MM        least distance between parts
  --margin MM         least distance from a part to the bed's edge
                      (both default to what the project's brim and skirt need)
  --turns HOW         any (default), quarter, or none: how parts may be turned
  --tolerance MM      how far an outline may lie outside its part (0.05)
  --tries N           how often a set that will not go in is tried (3)
  --time SECONDS      stop looking at each bed after this long
  --seed N            another seed, another search (0)";

struct Args {
    input: String,
    output: Option<String>,
    beds: Vec<usize>,
    spacing: Option<f64>,
    margin: Option<f64>,
    turns: Turns,
    tolerance: f64,
    tries: usize,
    time: Option<Duration>,
    seed: u64,
}

fn args(mut given: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut args = Args { input: String::new(), output: None, beds: Vec::new(), spacing: None, margin: None, turns: Turns::Any, tolerance: 0.05, tries: 3, time: None, seed: 0 };
    while let Some(arg) = given.next() {
        let mut value = |what: &str| given.next().ok_or_else(|| format!("{arg} needs {what}"));
        let number = |text: String| text.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(|| format!("{arg} {text}: not a number that can be used"));
        let whole = |text: String| text.parse::<u64>().map_err(|_| format!("{arg} {text}: not a whole number"));
        match arg.as_str() {
            "-h" | "--help" => return Err(String::new()),
            "-o" | "--output" => {
                let file = value("a file")?;
                if file.starts_with('-') {
                    return Err(format!("{arg} needs a file, and {file} is an option"));
                }
                args.output = Some(file);
            }
            "--bed" => match whole(value("a bed's number")?)? {
                0 => return Err("--bed 0: the first bed is 1".into()),
                bed => args.beds.push(bed as usize - 1),
            },
            "--spacing" => args.spacing = Some(number(value("a distance")?)?),
            "--margin" => args.margin = Some(number(value("a distance")?)?),
            "--tolerance" => args.tolerance = number(value("a distance")?)?,
            "--tries" => args.tries = whole(value("a count")?)? as usize,
            "--time" => args.time = Some(Duration::try_from_secs_f64(number(value("seconds")?)?).map_err(|_| format!("{arg}: too long a time"))?),
            "--seed" => args.seed = whole(value("a number")?)?,
            "--turns" => {
                args.turns = match value("any, quarter or none")?.as_str() {
                    "any" => Turns::Any,
                    "quarter" => Turns::Quarter,
                    "none" => Turns::AsPlaced,
                    other => return Err(format!("--turns {other}: any, quarter or none")),
                }
            }
            _ if arg.starts_with('-') => return Err(format!("{arg}: no such option")),
            _ if args.input.is_empty() => args.input = arg,
            _ => return Err(format!("{arg}: one project at a time")),
        }
    }
    if args.input.is_empty() {
        return Err(String::new());
    }
    Ok(args)
}

/// Says each count as it is found, on one line.
struct Progress {
    bed: usize,
    best: Layout,
}

impl Watch for Progress {
    fn found(&mut self, layout: &Layout) {
        let mut to = std::io::stderr();
        let _ = write!(to, "\rbed {}: {} sets", self.bed + 1, layout.sets).and_then(|()| to.flush());
        self.best = layout.clone();
    }
}

fn run(args: &Args) -> Result<(), String> {
    let bytes = std::fs::read(&args.input).map_err(|e| format!("{}: {e}", args.input))?;
    let project = pp_3mf::read(&bytes).map_err(|e| format!("{}: {e}", args.input))?;
    let offer = offered(&project.settings);
    let (spacing, margin) = (args.spacing.unwrap_or(offer.spacing_mm), args.margin.unwrap_or(offer.margin_mm));
    if let Some(bed) = args.beds.iter().find(|&&bed| bed >= project.beds.len()) {
        return Err(format!("--bed {}: the project has {} beds", bed + 1, project.beds.len()));
    }
    // Before the search, not after it.
    if let Some(output) = &args.output
        && let Some(folder) = Path::new(output).parent().filter(|folder| !folder.as_os_str().is_empty() && !folder.is_dir())
    {
        return Err(format!("{output}: there is no folder {}", folder.display()));
    }
    say!("{}: {} beds; parts {spacing} mm apart and {margin} mm from the edge", args.input, project.beds.len());

    let mut rewrites = Vec::new();
    let mut noted = Vec::new();
    for bed in (0..project.beds.len()).filter(|bed| args.beds.is_empty() || args.beds.contains(bed)) {
        let job = match job(&project, bed, spacing, margin, args.turns, &Options { tolerance_mm: args.tolerance }) {
            Ok(job) => job,
            Err(refused) => {
                say!("bed {}: left as it is: {refused}", bed + 1);
                continue;
            }
        };
        for note in &job.notes {
            if !noted.contains(note) {
                noted.push(note.clone());
            }
        }
        let request = Request { seed: args.seed, tries: args.tries, time: args.time, ..job.request.clone() };
        let mut progress = Progress { bed, best: Layout::default() };
        let outcome = nest(&request, &mut progress).map_err(|e| format!("bed {}: {e}", bed + 1))?;
        let _ = write!(std::io::stderr(), "\r                              \r");
        let why = match outcome.ended {
            Ended::Full => "there is no room for another".to_owned(),
            Ended::NoRoomFound => format!("another did not go in, in {} tries", args.tries.max(1)),
            Ended::OutOfTime => "the time was up".to_owned(),
            Ended::Stopped => "stopped".to_owned(),
            Ended::TooMany => format!("another would make more than {} copies", pp_nest::MOST_COPIES),
            Ended::Fault(measured) => format!("the next layout measured short and was thrown away, which is a fault in this tool: parts {:.4} mm apart, {:.4} mm from the edge", measured.between_mm, measured.edge_mm),
        };
        let copies = outcome.layout.placed.len();
        match outcome.layout.sets {
            0 => say!("bed {}: left as it is: not one set was found room for ({why})", bed + 1),
            1 => say!("bed {}: left as it is: one set fits, which it holds now ({why})", bed + 1),
            sets => {
                say!("bed {}: {sets} sets, {copies} parts ({why})", bed + 1);
                rewrites.push(Rewrite { bed, replicas: job.replicas(&project, &outcome.layout) });
            }
        }
        if !outcome.hulled.is_empty() {
            say!("bed {}: {} of its parts could only be nested as convex hulls, which wastes room", bed + 1, outcome.hulled.len());
        }
    }
    for note in noted {
        match note {
            Note::WipeTower => say!("note: the wipe tower is switched on. If the print uses more than one material, each bed needs room for a tower, and none has been left."),
            Note::KeptAreas => say!("note: the printer keeps part of its bed for itself, and parts may have been put there."),
            Note::InPieces { pieces, .. } => say!("note: a part is in {pieces} pieces seen from above. It was nested as the shape stretched round them all, which wastes the room between."),
        }
    }

    let Some(output) = &args.output else {
        say!("nothing written: no --output");
        return Ok(());
    };
    let written = pp_3mf::write(&bytes, &project, &rewrites).map_err(|e| format!("{output}: {e}"))?;
    // Whole or not at all, so that a project written over itself is never
    // left half a file.
    let part = format!("{output}.part");
    std::fs::write(&part, written).and_then(|()| std::fs::rename(&part, output)).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("{output}: {e}")
    })?;
    if rewrites.is_empty() {
        say!("written to {output} as it was: no bed gained a set");
    } else {
        say!("written to {output}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = match args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(why) => {
            if !why.is_empty() {
                complain!("{why}\n");
            }
            complain!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            complain!("{why}");
            ExitCode::FAILURE
        }
    }
}
