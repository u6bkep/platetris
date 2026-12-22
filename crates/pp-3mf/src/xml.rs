//! The slicers' small XML files, element by element. The model files,
//! which are large, are read in `model` without this.

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::Error;

pub(crate) enum Node<'a> {
    /// An element opens (or is empty: then it closes at once).
    Open { name: &'a str, attributes: &'a HashMap<String, String> },
    Close { name: &'a str },
}

/// Calls `each` for every element of the file as it opens and closes.
pub(crate) fn walk(file: &str, bytes: &[u8], mut each: impl FnMut(Node)) -> Result<(), Error> {
    let bad = |what: String| Error::Bad { file: file.to_owned(), what };
    let mut reader = Reader::from_reader(bytes);
    loop {
        match reader.read_event().map_err(|e| bad(format!("is not XML that can be read: {e}")))? {
            Event::Start(e) => each(Node::Open { name: e.name().as_ref(), attributes: &attributes(&e) }),
            Event::Empty(e) => {
                each(Node::Open { name: e.name().as_ref(), attributes: &attributes(&e) });
                each(Node::Close { name: e.name().as_ref() });
            }
            Event::End(e) => each(Node::Close { name: e.name().as_ref() }),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

fn attributes(e: &BytesStart) -> HashMap<String, String> {
    e.attributes()
        .flatten()
        .filter_map(|a| Some((a.key.as_ref().to_owned(), a.normalized_value(XmlVersion::Implicit1_0).ok()?.into_owned())))
        .collect()
}
