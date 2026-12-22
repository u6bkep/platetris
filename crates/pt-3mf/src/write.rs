//! Writes a project back with other instances on some of its beds
//! (`docs/design.md` section 7).
//!
//! What comes out is the archive that went in, with as little changed as
//! can be. Nothing is taken out of a file. An instance that is replaced
//! stays, with the transform of its first copy: one attribute's value.
//! Each further copy is a new object and a new build item, put in just
//! before the tags that close the model's resources and its build, and the
//! slicer's own count or list of instances is added to. Every other byte
//! of those files, and every other entry of the archive, is as it was.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use pt_model::{Project, Replica, Slicer, Transform};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::{Archive, Error, bambu, main_model, prusa};

/// What a bed is to hold in place of its own printed instances.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewrite {
    /// Index into [`Project::beds`].
    pub bed: usize,
    /// Copies of the bed's printed instances: at least one of each.
    pub replicas: Vec<Replica>,
}

/// `bytes`, the 3MF `project` was read from, with the beds named holding
/// their replicas. Asked for nothing, it gives the bytes back as they
/// are.
///
/// An instance that is replaced becomes its first copy, and its further
/// copies come after every instance the file had: read again, the
/// project's other instances are in the order they were, each as it was.
pub fn write(bytes: &[u8], project: &Project, beds: &[Rewrite]) -> Result<Vec<u8>, Error> {
    let places = places(project, beds)?;
    let mut archive = Archive::open(bytes)?;
    if places.is_empty() {
        return Ok(bytes.to_vec());
    }
    let main = main_model(&mut archive)?;
    let model = archive.needed(&main)?;
    let scan = scan(&main, &model)?;
    if scan.items.len() != project.instances.len() {
        return Err(cannot(format!("the file has {} build items and the project {} instances: they are not the same project", scan.items.len(), project.instances.len())));
    }

    let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
    let mut dropped: HashSet<String> = HashSet::new();
    match project.slicer {
        Slicer::Prusa => {
            let added = prusa_model(&model, &scan, &places, &mut changed, &main)?;
            if let Some(config) = archive.file(prusa::OBJECTS)? {
                changed.insert(prusa::OBJECTS.to_owned(), prusa_counts(&config, &scan, &added)?);
            }
        }
        Slicer::Bambu => {
            let settings = archive.needed(bambu::OBJECTS)?;
            let numbers = bambu_files(project, &model, &scan, &settings, &places, &mut changed, &main)?;
            // What the slicer worked out from where things were: it works
            // it out again. A sliced plate's G-code above all must not
            // outlive the layout it was sliced from.
            for number in numbers {
                for stale in [format!("Metadata/plate_{number}.json"), format!("Metadata/plate_{number}.gcode"), format!("Metadata/plate_{number}.gcode.md5")] {
                    dropped.insert(stale);
                }
            }
        }
    }
    archive.repacked(&changed, &dropped)
}

fn cannot(why: String) -> Error {
    Error::CannotWrite(why)
}

/// For each instance that is replaced, where its copies go.
type Places = BTreeMap<usize, Vec<Transform>>;

fn places(project: &Project, beds: &[Rewrite]) -> Result<Places, Error> {
    let mut places = Places::new();
    let mut named = HashSet::new();
    for rewrite in beds {
        let bed = project.beds.get(rewrite.bed).ok_or_else(|| cannot(format!("the project has no bed {}", rewrite.bed)))?;
        if !named.insert(rewrite.bed) {
            return Err(cannot(format!("bed {} is given twice", rewrite.bed)));
        }
        let printed: Vec<usize> = bed.instances.iter().copied().filter(|&i| project.instances[i].printable).collect();
        for &instance in &printed {
            places.insert(instance, Vec::new());
        }
        for replica in &rewrite.replicas {
            if !printed.contains(&replica.of) {
                return Err(cannot(format!("bed {} is given a copy of instance {}, which is not one of its printed instances", rewrite.bed, replica.of)));
            }
            let t = &replica.transform;
            if t.linear.iter().flatten().chain(&t.translation).any(|x| !x.is_finite()) {
                return Err(cannot(format!("a copy of instance {} is placed nowhere", replica.of)));
            }
            places.entry(replica.of).or_default().push(replica.transform);
        }
        // An instance with no copy would leave its object in the file with
        // nothing to say where it is.
        if let Some(none) = printed.iter().find(|i| places[i].is_empty()) {
            return Err(cannot(format!("bed {} is given no copy of its instance {none}", rewrite.bed)));
        }
    }
    Ok(places)
}

/// A transform as a file has it: twelve numbers.
fn transform_text(t: &Transform) -> String {
    // What a turn leaves of a nought (6e-17) is written as nought.
    let number = |x: f64| if x.abs() < 1e-12 { "0".to_owned() } else { format!("{x}") };
    t.linear.iter().flatten().chain(&t.translation).map(|&x| number(x)).collect::<Vec<_>>().join(" ")
}

/// Changes to a file's text, by where in it they are.
struct Edits<'a> {
    text: &'a [u8],
    edits: Vec<(Range<usize>, Vec<u8>)>,
}

impl<'a> Edits<'a> {
    fn new(text: &'a [u8]) -> Self {
        Self { text, edits: Vec::new() }
    }

    fn replace(&mut self, range: Range<usize>, with: impl Into<Vec<u8>>) {
        self.edits.push((range, with.into()));
    }

    /// Puts elements in just before a closing tag that begins at `at`,
    /// each on a line of its own, set in as that tag's line is and a
    /// little more.
    fn insert_before_close(&mut self, at: usize, elements: &[Vec<u8>]) {
        // The closing tag's own indent: the blanks before it, if they are
        // all that its line has before it.
        let mut start = at;
        while start > 0 && matches!(self.text[start - 1], b' ' | b'\t') {
            start -= 1;
        }
        let indent: &[u8] = if start == 0 || self.text[start - 1] == b'\n' { &self.text[start..at] } else { b"" };
        let mut what = Vec::new();
        for element in elements {
            what.extend_from_slice(b" ");
            what.extend_from_slice(element);
            what.push(b'\n');
            what.extend_from_slice(indent);
        }
        self.replace(at..at, what);
    }

    fn done(mut self) -> Result<Vec<u8>, Error> {
        // Insertions at one place stay in the order they were made.
        self.edits.sort_by_key(|(range, _)| (range.start, range.end));
        let mut out = Vec::with_capacity(self.text.len() + self.edits.iter().map(|(_, with)| with.len()).sum::<usize>());
        let mut at = 0;
        for (range, with) in &self.edits {
            if range.start < at {
                return Err(cannot("two changes fall on one place in a file, which is a fault in this tool".into()));
            }
            out.extend_from_slice(&self.text[at..range.start]);
            out.extend_from_slice(with);
            at = range.end;
        }
        out.extend_from_slice(&self.text[at..]);
        Ok(out)
    }
}

/// A change to one attribute of a tag.
struct Set<'a> {
    name: &'a str,
    value: String,
    /// Add the attribute if the tag has none of the name. Otherwise a tag
    /// without it is left without it.
    or_add: bool,
}

fn set(name: &str, value: impl ToString) -> Set<'_> {
    Set { name, value: value.to_string(), or_add: true }
}

fn set_if_there(name: &str, value: impl ToString) -> Set<'_> {
    Set { name, value: value.to_string(), or_add: false }
}

/// An opening tag's text with the values of some attributes changed, and
/// every other byte of it as it was. An attribute is known by its whole
/// name, prefix and all. `None` for text that is not an opening tag as
/// this reads one.
fn with_attributes(tag: &[u8], changes: &[Set]) -> Option<Vec<u8>> {
    let blank = |b: u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    let mut at = 1;
    while at < tag.len() && !blank(tag[at]) && !matches!(tag[at], b'/' | b'>') {
        at += 1;
    }
    let mut edits = Edits::new(tag);
    let mut made = vec![false; changes.len()];
    let end = loop {
        let before = at;
        while at < tag.len() && blank(tag[at]) {
            at += 1;
        }
        match tag.get(at)? {
            b'/' | b'>' => break before,
            _ => {}
        }
        let name = at;
        while at < tag.len() && !blank(tag[at]) && tag[at] != b'=' {
            at += 1;
        }
        let name = &tag[name..at];
        while at < tag.len() && blank(tag[at]) {
            at += 1;
        }
        if *tag.get(at)? != b'=' {
            return None;
        }
        at += 1;
        while at < tag.len() && blank(tag[at]) {
            at += 1;
        }
        let quote = *tag.get(at)?;
        if !matches!(quote, b'"' | b'\'') {
            return None;
        }
        let value = at + 1;
        at = value + tag[value..].iter().position(|&b| b == quote)?;
        if let Some(i) = changes.iter().position(|change| change.name.as_bytes() == name) {
            made[i] = true;
            edits.replace(value..at, changes[i].value.as_bytes());
        }
        at += 1;
    };
    // The values written are numbers and ids: none has a quote in it.
    let more: String = changes.iter().zip(&made).filter(|(change, made)| change.or_add && !**made).map(|(change, _)| format!(" {}=\"{}\"", change.name, change.value)).collect();
    edits.replace(end..end, more);
    edits.done().ok()
}

fn unreadable(file: &str) -> impl Fn(quick_xml::Error) -> Error + '_ {
    move |e| Error::Bad { file: file.to_owned(), what: format!("is not XML that can be read: {e}") }
}

/// Reads a file's elements one by one, with where each is in the text.
fn each_element<'a>(file: &str, text: &'a [u8], mut each: impl FnMut(Event<'a>, Range<usize>) -> Result<(), Error>) -> Result<(), Error> {
    let mut reader = Reader::from_reader(text);
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(unreadable(file))?;
        if matches!(event, Event::Eof) {
            return Ok(());
        }
        each(event, before..reader.buffer_position() as usize)?;
    }
}

/// An object of the main model, as text.
struct ObjectSpan {
    id: u32,
    /// The whole element.
    span: Range<usize>,
    /// The object it is an instance of: it is nothing but that one object
    /// of this file, unmoved. PrusaSlicer writes an instance so.
    instance_of: Option<u32>,
}

struct ItemSpan {
    /// The whole element, and its opening tag.
    span: Range<usize>,
    tag: Range<usize>,
    object: u32,
}

/// The namespace of 3MF's production extension, which asks a UUID of
/// every object, component and build item.
const PRODUCTION: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";

/// Where the main model's objects and build items are in its text.
struct Scan {
    objects: Vec<ObjectSpan>,
    items: Vec<ItemSpan>,
    /// Where `</resources>` begins.
    resources_end: usize,
    /// Where `</build>` begins.
    build_end: usize,
    /// The greatest id any resource has: objects and all else share them.
    most_id: u32,
    /// The production extension's `UUID` attribute as this file names it
    /// (`p:UUID`), if it uses the extension, and every value it has.
    uuid: Option<String>,
    uuids: HashSet<String>,
}

impl Scan {
    fn object(&self, id: u32) -> Option<&ObjectSpan> {
        self.objects.iter().find(|object| object.id == id)
    }

    /// The object an item's is an instance of, at whatever remove.
    fn part(&self, mut id: u32) -> u32 {
        // No further than there are objects: a ring of them ends.
        for _ in 0..self.objects.len() {
            match self.object(id).and_then(|object| object.instance_of) {
                Some(of) => id = of,
                None => break,
            }
        }
        id
    }
}

/// Ids for new resources: above every id the file has, and no higher
/// than 3MF allows.
struct Fresh(u32);

impl Fresh {
    fn next(&mut self) -> Result<u32, Error> {
        if self.0 >= i32::MAX as u32 {
            return Err(cannot("the file's ids are too great for there to be more".into()));
        }
        self.0 += 1;
        Ok(self.0)
    }
}

fn scan(file: &str, text: &[u8]) -> Result<Scan, Error> {
    let bad = |what: &str| Error::Bad { file: file.to_owned(), what: what.to_owned() };
    let mut scan = Scan { objects: Vec::new(), items: Vec::new(), resources_end: 0, build_end: 0, most_id: 0, uuid: None, uuids: HashSet::new() };
    // The object being read: where it began, its id, its components (the
    // object each names, when it is of this file and unmoved), and whether
    // it has a mesh.
    let mut object: Option<(usize, u32, Vec<Option<u32>>, bool)> = None;
    let mut item: Option<(Range<usize>, u32)> = None;
    // How deep the element being read is, and how deep `<resources>` is.
    let mut depth: usize = 0;
    let mut resources: Option<usize> = None;
    each_element(file, text, |event, at| {
        let (e, empty) = match &event {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(e) => {
                depth = depth.saturating_sub(1);
                match e.name().as_ref() {
                    "object" => {
                        if let Some((start, id, components, mesh)) = object.take() {
                            let instance_of = match (mesh, components.as_slice()) {
                                (false, [Some(one)]) => Some(*one),
                                _ => None,
                            };
                            scan.objects.push(ObjectSpan { id, span: start..at.end, instance_of });
                        }
                    }
                    "item" => {
                        if let Some((tag, named)) = item.take() {
                            scan.items.push(ItemSpan { span: tag.start..at.end, tag, object: named });
                        }
                    }
                    "resources" if resources == Some(depth) => scan.resources_end = at.start,
                    "build" => scan.build_end = at.start,
                    _ => {}
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let attribute = |name: &str| crate::model::attribute(e, name);
        if depth == 0 {
            let mut attributes = e.attributes();
            attributes.with_checks(false);
            scan.uuid = attributes.flatten().find(|a| a.key.as_ref().starts_with("xmlns:") && a.value == PRODUCTION).map(|a| format!("{}:UUID", &a.key.as_ref()["xmlns:".len()..]));
        }
        if let Some(value) = scan.uuid.as_deref().and_then(attribute) {
            scan.uuids.insert(value.to_ascii_lowercase());
        }
        if resources.is_some_and(|resources| depth == resources + 1)
            && let Some(id) = attribute("id").and_then(|id| id.parse::<u32>().ok())
        {
            scan.most_id = scan.most_id.max(id);
        }
        match e.name().as_ref() {
            "resources" if resources.is_none() && !empty => resources = Some(depth),
            "object" => {
                if object.is_some() || item.is_some() {
                    return Err(bad("has an object inside another element of its kind"));
                }
                let id = attribute("id").and_then(|id| id.parse().ok()).ok_or_else(|| bad("has an object with no id"))?;
                if empty {
                    scan.objects.push(ObjectSpan { id, span: at.clone(), instance_of: None });
                } else {
                    object = Some((at.start, id, Vec::new(), false));
                }
            }
            "mesh" => {
                if let Some(object) = object.as_mut() {
                    object.3 = true;
                }
            }
            "component" => {
                if let Some(object) = object.as_mut() {
                    let mut attributes = e.attributes();
                    attributes.with_checks(false);
                    let plain = attributes.flatten().all(|a| a.key.as_ref() == "objectid");
                    object.2.push(attribute("objectid").and_then(|id| id.parse().ok()).filter(|_| plain));
                }
            }
            "item" => {
                if item.is_some() || object.is_some() {
                    return Err(bad("has a build item inside another element"));
                }
                let named = attribute("objectid").and_then(|id| id.parse().ok()).ok_or_else(|| bad("has a build item that names no object"))?;
                if empty {
                    scan.items.push(ItemSpan { span: at.clone(), tag: at.clone(), object: named });
                } else {
                    item = Some((at.clone(), named));
                }
            }
            _ => {}
        }
        if !empty {
            depth += 1;
        }
        Ok(())
    })?;
    if scan.resources_end == 0 || scan.build_end == 0 {
        return Err(bad("has no resources or no build to write to"));
    }
    Ok(scan)
}

fn retagged(file: &str, tag: &[u8], changes: &[Set]) -> Result<Vec<u8>, Error> {
    with_attributes(tag, changes).ok_or_else(|| Error::Bad { file: file.to_owned(), what: format!("has a tag this tool cannot write to: {}", String::from_utf8_lossy(&tag[..tag.len().min(80)])) })
}

/// A UUID no object, component or build item of the file has, and none
/// given before: `kind` is its middle, and `number` and `nth` its ends.
fn fresh_uuid(scan: &Scan, taken: &mut HashSet<String>, kind: &str, number: u32, nth: usize) -> String {
    (u64::from(number)..)
        .map(|n| format!("{n:08x}-{kind}-{nth:012x}"))
        .find(|uuid| !scan.uuids.contains(uuid) && taken.insert(uuid.clone()))
        .expect("numbers without end")
}

/// The main model with each replaced instance's build item given its
/// first copy's transform, and for each further copy a build item, which
/// is the instance's own with another object and transform, and the
/// object `new_object` makes for it. `each_added` is told of every such
/// copy: the replaced instance and the new object's id.
fn model_edits(
    main: &str,
    model: &[u8],
    scan: &Scan,
    places: &Places,
    mut new_object: impl FnMut(&ItemSpan, u32, &mut HashSet<String>) -> Result<Vec<u8>, Error>,
    mut each_added: impl FnMut(usize, u32) -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let mut edits = Edits::new(model);
    let mut fresh = Fresh(scan.most_id);
    let mut taken = HashSet::new();
    let (mut objects, mut items) = (Vec::new(), Vec::new());
    for (&instance, copies) in places {
        let item = &scan.items[instance];
        let tag = &model[item.tag.clone()];
        edits.replace(item.tag.clone(), retagged(main, tag, &[set("transform", transform_text(&copies[0]))])?);
        for copy in &copies[1..] {
            let id = fresh.next()?;
            objects.push(new_object(item, id, &mut taken)?);
            let mut changes = vec![set("objectid", id), set("transform", transform_text(copy))];
            if let Some(uuid) = &scan.uuid {
                changes.push(set_if_there(uuid, fresh_uuid(scan, &mut taken, "b1ec-4553-aec9", id, 0)));
            }
            // The item whole, whatever it holds, under its new tag.
            items.push([retagged(main, tag, &changes)?, model[item.tag.end..item.span.end].to_vec()].concat());
            each_added(instance, id)?;
        }
    }
    edits.insert_before_close(scan.resources_end, &objects);
    edits.insert_before_close(scan.build_end, &items);
    edits.done()
}

/// PrusaSlicer's model (section 2): a further instance of a part is an
/// object that is nothing but the part's object again, with a build
/// item. Returns how many instances each part gained, by its object's id.
fn prusa_model(model: &[u8], scan: &Scan, places: &Places, changed: &mut HashMap<String, Vec<u8>>, main: &str) -> Result<HashMap<u32, usize>, Error> {
    let mut added: HashMap<u32, usize> = HashMap::new();
    let edited = model_edits(
        main,
        model,
        scan,
        places,
        |item, id, _| Ok(format!("<object id=\"{id}\" type=\"model\"><components><component objectid=\"{}\"/></components></object>", scan.part(item.object)).into_bytes()),
        |instance, _| {
            *added.entry(scan.part(scan.items[instance].object)).or_insert(0) += 1;
            Ok(())
        },
    )?;
    changed.insert(main.to_owned(), edited);
    Ok(added)
}

/// PrusaSlicer's own count of each part's instances, added to.
fn prusa_counts(config: &[u8], scan: &Scan, added: &HashMap<u32, usize>) -> Result<Vec<u8>, Error> {
    let mut edits = Edits::new(config);
    each_element(prusa::OBJECTS, config, |event, at| {
        if let Event::Start(e) | Event::Empty(e) = &event
            && e.name().as_ref() == "object"
            && let Some(id) = crate::model::attribute(e, "id").and_then(|id| id.parse::<u32>().ok())
            && let Some(more) = added.get(&id)
        {
            // What it says now, or failing that what the model has.
            let now = crate::model::attribute(e, "instances_count").and_then(|count| count.parse::<usize>().ok()).unwrap_or_else(|| scan.items.iter().filter(|item| scan.part(item.object) == id).count());
            edits.replace(at.clone(), retagged(prusa::OBJECTS, &config[at], &[set("instances_count", now + more)])?);
        }
        Ok(())
    })?;
    edits.done()
}

/// An element's text with the opening tags of some of its elements
/// changed: `change` is given each tag's name and which of that name it
/// is, and says what to set.
fn with_tags<'a>(file: &str, text: &[u8], mut change: impl FnMut(&str, usize) -> Vec<Set<'a>>) -> Result<Vec<u8>, Error> {
    let mut edits = Edits::new(text);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut failed = None;
    each_element(file, text, |event, at| {
        if let Event::Start(e) | Event::Empty(e) = &event {
            let name = e.name().as_ref().to_owned();
            let nth = seen.entry(name.clone()).or_insert(0);
            let changes = change(&name, *nth);
            *nth += 1;
            if !changes.is_empty() {
                match retagged(file, &text[at.clone()], &changes) {
                    Ok(tag) => edits.replace(at, tag),
                    Err(e) => failed = Some(e),
                }
            }
        }
        Ok(())
    })?;
    match failed {
        Some(e) => Err(e),
        None => edits.done(),
    }
}

/// Bambu Studio's files (section 2). There every instance is an object of
/// its own, with a build item, and the slicer's settings file has the
/// object's name, parts and settings, and each plate's list of what is on
/// it. A further copy of an instance is its object, its build item and
/// its settings written again under a new id, and listed on the same
/// plate. Returns the numbers of the plates changed.
fn bambu_files(project: &Project, model: &[u8], scan: &Scan, settings: &[u8], places: &Places, changed: &mut HashMap<String, Vec<u8>>, main: &str) -> Result<Vec<usize>, Error> {
    let notes = settings_scan(settings)?;
    let mut settings_edits = Edits::new(settings);
    let mut identify = notes.most_identify;
    let mut plates = HashSet::new();
    let mut listed: HashMap<usize, Vec<Vec<u8>>> = HashMap::new();
    for &instance in places.keys() {
        let named = scan.items[instance].object;
        if scan.items.iter().filter(|other| other.object == named).count() != 1 {
            return Err(cannot(format!("object {named} has more than one build item, which Bambu Studio does not write")));
        }
    }
    let edited = model_edits(
        main,
        model,
        scan,
        places,
        |item, id, taken| {
            let object = scan.object(item.object).ok_or_else(|| cannot(format!("the file has no object {}", item.object)))?;
            // The ids the production extension asks for: of our making,
            // and none the file has.
            with_tags(main, &model[object.span.clone()], |name, nth| match (name, nth, &scan.uuid) {
                ("object", 0, Some(uuid)) => vec![set("id", id), set_if_there(uuid, fresh_uuid(scan, taken, "61cb-4c03-9d28", id, 0))],
                ("object", 0, None) => vec![set("id", id)],
                ("component", nth, Some(uuid)) => vec![set_if_there(uuid, fresh_uuid(scan, taken, "b206-40ff-9872", id, nth))],
                _ => Vec::new(),
            })
        },
        |instance, id| {
            let source = scan.items[instance].object;
            let bed = project.instances[instance].bed.ok_or_else(|| cannot(format!("instance {instance} is on no plate")))?;
            let plate = notes.plates.get(bed).ok_or_else(|| cannot(format!("the file has no plate for bed {bed}")))?;
            plates.insert(plate.number);
            // Its name, filament and parts are its source's.
            if let Some(span) = notes.objects.get(&source) {
                let copied = with_tags(bambu::OBJECTS, &settings[span.clone()], |name, nth| if (name, nth) == ("object", 0) { vec![set("id", id)] } else { Vec::new() })?;
                settings_edits.replace(span.end..span.end, [b"\n  ".as_slice(), &copied].concat());
            }
            identify = identify.checked_add(1).ok_or_else(|| cannot("the file's identify_ids are too great for there to be more".into()))?;
            listed.entry(bed).or_default().push(
                format!("<model_instance>\n      <metadata key=\"object_id\" value=\"{id}\"/>\n      <metadata key=\"instance_id\" value=\"0\"/>\n      <metadata key=\"identify_id\" value=\"{identify}\"/>\n    </model_instance>").into_bytes(),
            );
            Ok(())
        },
    )?;
    for (bed, instances) in &listed {
        let end = notes.plates[*bed].end.ok_or_else(|| cannot(format!("plate {} is written with nothing in it, yet the project has instances on it", notes.plates[*bed].number)))?;
        settings_edits.insert_before_close(end, instances);
    }
    // A plate whose instances only moved has stale records too.
    for &instance in places.keys() {
        if let Some(plate) = project.instances[instance].bed.and_then(|bed| notes.plates.get(bed)) {
            plates.insert(plate.number);
        }
    }
    changed.insert(main.to_owned(), edited);
    changed.insert(bambu::OBJECTS.to_owned(), settings_edits.done()?);
    Ok(plates.into_iter().collect())
}

struct PlateSpan {
    /// Its `plater_id`.
    number: usize,
    /// Where its `</plate>` begins; none for a plate written `<plate/>`.
    end: Option<usize>,
}

struct SettingsScan {
    /// Each object's element, by its id.
    objects: HashMap<u32, Range<usize>>,
    /// In the order of their numbers, as the project's beds are.
    plates: Vec<PlateSpan>,
    /// The greatest `identify_id` any instance has.
    most_identify: u64,
}

/// Bambu Studio's settings file, read as `bambu::notes` reads it: what is
/// a plate, and which number it has, must be the same to both.
fn settings_scan(text: &[u8]) -> Result<SettingsScan, Error> {
    let mut scan = SettingsScan { objects: HashMap::new(), plates: Vec::new(), most_identify: 0 };
    let mut object: Option<(usize, Option<u32>)> = None;
    let mut plate: Option<usize> = None;
    let mut in_instance = false;
    each_element(bambu::OBJECTS, text, |event, at| {
        match &event {
            Event::Start(e) if e.name().as_ref() == "object" && plate.is_none() && object.is_none() => object = Some((at.start, crate::model::attribute(e, "id").and_then(|id| id.parse().ok()))),
            Event::End(e) if e.name().as_ref() == "object" => {
                if let Some((start, Some(id))) = object.take() {
                    scan.objects.insert(id, start..at.end);
                }
            }
            Event::Start(e) if e.name().as_ref() == "plate" => {
                scan.plates.push(PlateSpan { number: scan.plates.len() + 1, end: None });
                plate = Some(scan.plates.len() - 1);
            }
            Event::Empty(e) if e.name().as_ref() == "plate" => scan.plates.push(PlateSpan { number: scan.plates.len() + 1, end: None }),
            Event::End(e) if e.name().as_ref() == "plate" => {
                if let Some(index) = plate.take() {
                    scan.plates[index].end = Some(at.start);
                }
            }
            Event::Start(e) if e.name().as_ref() == "model_instance" && plate.is_some() => in_instance = true,
            Event::End(e) if e.name().as_ref() == "model_instance" => in_instance = false,
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "metadata" => {
                let (key, value) = (crate::model::attribute(e, "key"), crate::model::attribute(e, "value"));
                match (key.as_deref(), value.and_then(|value| value.parse::<u64>().ok())) {
                    (Some("plater_id"), Some(number)) if !in_instance => {
                        if let Some(index) = plate {
                            scan.plates[index].number = number as usize;
                        }
                    }
                    (Some("identify_id"), Some(id)) => scan.most_identify = scan.most_identify.max(id),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    scan.plates.sort_by_key(|plate| plate.number);
    Ok(scan)
}
