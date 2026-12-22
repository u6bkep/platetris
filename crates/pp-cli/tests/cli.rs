//! The command-line tool run on the sample projects in
//! `print-packer/examples/`, beside the repository. A sample that is not
//! there skips its test.
//!
//! The tests marked `ignore` have the slicers themselves open what the
//! tool wrote, save it again and slice it (`docs/design.md` section 9).
//! They need PrusaSlicer on the path and Bambu Studio as a flatpak, and
//! are run with `cargo test -p pp-cli -- --ignored`.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use pp_model::Project;

fn sample(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(format!("{}/../../../examples/{name}", env!("CARGO_MANIFEST_DIR")));
    if !path.exists() {
        eprintln!("skipped: no {}", path.display());
        return None;
    }
    Some(path)
}

/// Where a test writes. It is under the repository, and so under the home
/// directory, which is all that a flatpak sees.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(path: &Path) -> Project {
    pp_3mf::read(&std::fs::read(path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Runs the tool, and gives what it said.
fn packed(input: &Path, output: &Path, more: &[&str]) -> String {
    let ran = Command::new(env!("CARGO_BIN_EXE_print-packer")).arg(input).arg("-o").arg(output).args(more).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(ran.status.success(), "{said}\n{}", String::from_utf8_lossy(&ran.stderr));
    said
}

fn sets(project: &Project) -> Vec<Vec<(usize, usize)>> {
    let parts = project.parts();
    (0..project.beds.len()).map(|bed| project.set(bed, &parts)).collect()
}

/// Every instance's transform on a bed, to a thousandth, sorted.
fn lying(project: &Project, bed: usize) -> Vec<Vec<i64>> {
    let mut all: Vec<Vec<i64>> = project.beds[bed].instances.iter().map(|&i| numbers(&project.instances[i].transform)).collect();
    all.sort();
    all
}

fn numbers(t: &pp_model::Transform) -> Vec<i64> {
    t.linear.iter().flatten().chain(&t.translation).map(|x| (x * 1e3).round() as i64).collect()
}

#[test]
fn a_project_is_packed_from_a_file_to_a_file() {
    let Some(input) = sample("oven display mounts.3mf") else { return };
    let output = scratch("packed").join("oven.3mf");
    // Two seconds a bed find all that there is to find (section 6).
    let said = packed(&input, &output, &["--time", "2"]);
    assert!(said.contains("bed 1: 2 sets, 8 parts"), "{said}");
    assert!(said.contains("bed 4: 8 sets, 24 parts"), "{said}");
    assert!(said.contains("note: the wipe tower is switched on"), "{said}");
    let project = read(&output);
    assert_eq!(sets(&project), vec![vec![(0, 6), (1, 2)], vec![(0, 6), (1, 2)], vec![(0, 6), (1, 2)], vec![(0, 24)]]);
}

#[test]
fn a_bed_that_holds_all_that_fits_is_left_as_it_is() {
    let Some(input) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    let output = scratch("packed").join("bambu-plate-1.3mf");
    let said = packed(&input, &output, &["--bed", "1"]);
    assert!(said.contains("bed 1: left as it is: one set fits"), "{said}");
    assert!(said.contains("as it was: no bed gained a set"), "{said}");
    // Byte for byte.
    assert!(std::fs::read(&input).unwrap() == std::fs::read(&output).unwrap());
}

#[test]
fn what_it_is_not_given_right_it_says() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_print-packer")).args(args).output().unwrap();
    let no_file = run(&[]);
    assert_eq!(no_file.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_file.stderr).contains("print-packer IN.3mf -o OUT.3mf"));
    let no_option = run(&["a.3mf", "--sideways"]);
    assert_eq!(no_option.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_option.stderr).contains("--sideways: no such option"));
    // An option where the output's name should be, and an output that
    // could not be written, said before any search is made.
    let option_for_file = run(&["a.3mf", "-o", "--bed"]);
    assert_eq!(option_for_file.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&option_for_file.stderr).contains("-o needs a file"));
    if let Some(input) = sample("oven display mounts.3mf") {
        let nowhere = run(&[input.to_str().unwrap(), "-o", "/no/such/folder/out.3mf"]);
        assert_eq!(nowhere.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&nowhere.stderr).contains("there is no folder /no/such/folder"));
        assert!(nowhere.stdout.is_empty());
    }
    let missing = run(&["/no/such/project.3mf"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("/no/such/project.3mf"));
}

/// The build items of a 3MF's main model, as transforms to a thousandth,
/// sorted. PrusaSlicer's command line saves a model without its settings,
/// which `pp-3mf` will not read as a project.
fn items(path: &Path) -> Vec<Vec<i64>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut model = String::new();
    archive.by_name("3D/3dmodel.model").unwrap().read_to_string(&mut model).unwrap();
    let mut all: Vec<Vec<i64>> = model
        .split("<item ")
        .skip(1)
        .map(|item| {
            let transform = item.split("transform=\"").nth(1).unwrap().split('"').next().unwrap();
            transform.split_whitespace().map(|x| (x.parse::<f64>().unwrap() * 1e3).round() as i64).collect()
        })
        .collect();
    all.sort();
    all
}

#[test]
#[ignore = "needs PrusaSlicer"]
fn prusaslicer_opens_saves_and_slices_what_is_written() {
    for name in ["oven display mounts.3mf", "paper_slicer_v2d_body.3mf"] {
        let Some(input) = sample(name) else { continue };
        let dir = scratch("prusaslicer");
        let (packed_to, saved, sliced) = (dir.join(name), dir.join(format!("saved-{name}")), dir.join(format!("{name}.gcode")));
        packed(&input, &packed_to, &["--time", "3"]);
        let project = read(&packed_to);
        assert!(project.instances.len() > read(&input).instances.len(), "{name}");

        // Opened and saved again, it has every instance where it was put.
        let ran = Command::new("prusa-slicer").arg("--dont-arrange").arg("--export-3mf").arg("-o").arg(&saved).arg(&packed_to).output().unwrap();
        assert!(ran.status.success(), "{name}: {}", String::from_utf8_lossy(&ran.stderr));
        let mut written: Vec<Vec<i64>> = project.instances.iter().map(|i| numbers(&i.transform)).collect();
        written.sort();
        assert_eq!(items(&saved), written, "{name}");

        // And it slices.
        let _ = std::fs::remove_file(&sliced);
        let ran = Command::new("prusa-slicer").arg("--export-gcode").arg("-o").arg(&sliced).arg(&packed_to).output().unwrap();
        assert!(ran.status.success(), "{name}: {}", String::from_utf8_lossy(&ran.stderr));
        assert!(std::fs::metadata(&sliced).unwrap().len() > 100_000, "{name}");
    }
}

#[test]
#[ignore = "needs Bambu Studio as a flatpak"]
fn bambu_studio_opens_saves_and_slices_what_is_written() {
    let Some(input) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    let dir = scratch("bambustudio");
    let packed_to = dir.join("packed.3mf");
    packed(&input, &packed_to, &["--time", "3"]);
    let project = read(&packed_to);
    assert_eq!(sets(&project)[1], vec![(0, 6), (1, 6)]);

    let studio = |more: &[&str]| {
        let _ = std::fs::remove_file(dir.join("result.json"));
        let ran = Command::new("flatpak").args(["run", "com.bambulab.BambuStudio", "--outputdir"]).arg(&dir).args(more).arg(&packed_to).output().unwrap();
        let result = std::fs::read_to_string(dir.join("result.json")).unwrap_or_default();
        assert!(ran.status.success() && result.contains("\"return_code\": 0"), "{result}\n{}", String::from_utf8_lossy(&ran.stderr));
    };
    // Opened and saved again: the slicer works out afresh which plate
    // each instance is on, and has them all on the plates they were put
    // on, where they were put.
    studio(&["--export-3mf", "saved.3mf"]);
    let saved = read(&dir.join("saved.3mf"));
    assert_eq!(sets(&saved), sets(&project));
    for bed in 0..2 {
        assert_eq!(lying(&saved, bed), lying(&project, bed), "plate {}", bed + 1);
    }
    // And the plate that was filled slices.
    studio(&["--slice", "2", "--export-3mf", "sliced.3mf"]);
    assert!(std::fs::metadata(dir.join("sliced.3mf")).unwrap().len() > 1_000_000);
}
