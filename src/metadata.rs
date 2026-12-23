//! Reading, editing and removing document metadata (author, title, company and so on).
//! Everything happens in memory, so no readable copy is written anywhere.
//!
//! Word, Excel, PowerPoint and OpenDocument files are zip packages with small XML parts
//! for metadata. PDFs have an Info dictionary and sometimes an XMP copy of it.

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::NsReader;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const CORE: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const TERMS: &str = "http://purl.org/dc/terms/";
const APP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const ODF_META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";
const ODF_OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const EMPTY_CUSTOM: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties""#,
    r#" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"/>"#
);
const LARGEST_PART: u64 = 8 * 1024 * 1024;

const CORE_PART: &str = "docProps/core.xml";
const APP_PART: &str = "docProps/app.xml";
const CUSTOM_PART: &str = "docProps/custom.xml";
const ODF_PART: &str = "meta.xml";

/// Every editable field, in the order the window shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Title,
    Subject,
    Author,
    Keywords,
    Comments,
    LastModifiedBy,
    Category,
    Company,
    Manager,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::Title => "Title",
            Field::Subject => "Subject",
            Field::Author => "Author",
            Field::Keywords => "Keywords",
            Field::Comments => "Comments",
            Field::LastModifiedBy => "Last modified by",
            Field::Category => "Category",
            Field::Company => "Company",
            Field::Manager => "Manager",
        }
    }
}

pub type Fields = BTreeMap<Field, String>;

#[derive(Default, Debug)]
pub struct Metadata {
    pub supported: bool,
    pub format: &'static str,
    pub fields: Fields,
    /// Read-only details as (label, value).
    pub info: Vec<(&'static str, String)>,
    pub notes: Vec<&'static str>,
}

pub enum Edit<'a> {
    Set(&'a Fields),
    /// Removes everything that identifies people, software or editing history.
    RemoveAll,
}

struct Name {
    field: Field,
    space: &'static str,
    local: &'static str,
    prefix: &'static str,
}

const fn name(field: Field, space: &'static str, local: &'static str, prefix: &'static str) -> Name {
    Name { field, space, local, prefix }
}

const CORE_FIELDS: &[Name] = &[
    name(Field::Title, DC, "title", "dc"),
    name(Field::Subject, DC, "subject", "dc"),
    name(Field::Author, DC, "creator", "dc"),
    name(Field::Keywords, CORE, "keywords", "cp"),
    name(Field::Comments, DC, "description", "dc"),
    name(Field::LastModifiedBy, CORE, "lastModifiedBy", "cp"),
    name(Field::Category, CORE, "category", "cp"),
];
const APP_FIELDS: &[Name] = &[name(Field::Company, APP, "Company", ""), name(Field::Manager, APP, "Manager", "")];
const ODF_FIELDS: &[Name] = &[
    name(Field::Title, DC, "title", "dc"),
    name(Field::Subject, DC, "subject", "dc"),
    name(Field::Author, ODF_META, "initial-creator", "meta"),
    name(Field::Keywords, ODF_META, "keyword", "meta"),
    name(Field::Comments, DC, "description", "dc"),
    name(Field::LastModifiedBy, DC, "creator", "dc"),
];
const PDF_FIELDS: &[(Field, &[u8])] =
    &[(Field::Title, b"Title"), (Field::Subject, b"Subject"), (Field::Author, b"Author"), (Field::Keywords, b"Keywords")];

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Office,
    OpenDocument,
    Pdf,
}

fn format_of(file_name: &str) -> Option<Format> {
    match crate::files::split_name(file_name).1.to_lowercase().as_str() {
        ".docx" | ".xlsx" | ".pptx" => Some(Format::Office),
        ".odt" | ".ods" | ".odp" => Some(Format::OpenDocument),
        ".pdf" => Some(Format::Pdf),
        _ => None,
    }
}

pub fn has_metadata(file_name: &str) -> bool {
    format_of(file_name).is_some()
}

pub fn read(file_name: &str, data: &[u8]) -> Result<Metadata, String> {
    match format_of(file_name) {
        Some(Format::Office) => read_office(data),
        Some(Format::OpenDocument) => read_open_document(data),
        Some(Format::Pdf) => read_pdf(data),
        None => Ok(Metadata { notes: vec!["This file type has no built-in document properties to edit."], ..Metadata::default() }),
    }
}

pub fn edit(file_name: &str, data: &[u8], edit: Edit) -> Result<Vec<u8>, String> {
    match format_of(file_name) {
        Some(Format::Office) => edit_office(data, edit),
        Some(Format::OpenDocument) => edit_open_document(data, edit),
        Some(Format::Pdf) => edit_pdf(data, edit),
        None => Err("this file type has no editable metadata".into()),
    }
}

// ---- XML ----

struct Child {
    space: String,
    local: String,
    start: usize,
    end: usize,
    text: String,
}

/// An element and its direct children with byte positions, so an edit can replace just
/// those bytes and leave the rest of the document exactly as it was.
struct Section {
    start: usize,
    end: usize,
    self_closing: bool,
    raw_name: String,
    children: Vec<Child>,
}

fn find_section(xml: &[u8], space: &str, local: &str) -> Result<Section, String> {
    let damaged = |_| "the document’s properties are damaged".to_string();
    let text = std::str::from_utf8(xml).map_err(|_| "the document’s properties use an unusual text encoding")?;
    let mut reader = NsReader::from_str(text);
    let mut section: Option<Section> = None;
    // How deep we are inside the section: 0 is its direct content.
    let mut depth = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let (resolved, event) = reader.read_resolved_event().map_err(damaged)?;
        let own_space = match resolved {
            ResolveResult::Bound(namespace) => namespace.into_inner().to_string(),
            _ => String::new(),
        };
        let event = event.into_owned();
        let after = reader.buffer_position() as usize;
        let element = match &event {
            Event::Start(element) => Some((element, false)),
            Event::Empty(element) => Some((element, true)),
            _ => None,
        };
        if let Some((element, empty)) = element {
            let own_local = element.local_name().into_inner().to_string();
            match &mut section {
                None if own_space == space && own_local == local => {
                    let found = Section {
                        start: after,
                        end: after,
                        self_closing: empty,
                        raw_name: element.name().into_inner().to_string(),
                        children: Vec::new(),
                    };
                    if empty {
                        return Ok(found);
                    }
                    section = Some(found);
                }
                None => {}
                Some(found) => {
                    if depth == 0 {
                        found.children.push(Child { space: own_space, local: own_local, start: before, end: after, text: String::new() });
                    }
                    if !empty {
                        depth += 1;
                    }
                }
            }
            continue;
        }
        match (&event, &mut section) {
            (Event::Eof, _) => return Err("metadata section not found".into()),
            (_, None) => {}
            (Event::End(_), Some(_)) if depth == 0 => {
                let mut found = section.unwrap();
                found.end = before;
                for child in &mut found.children {
                    child.text = child.text.trim().to_string();
                }
                return Ok(found);
            }
            (Event::End(_), Some(found)) => {
                depth -= 1;
                if depth == 0 {
                    if let Some(child) = found.children.last_mut() {
                        child.end = after;
                    }
                }
            }
            (other, Some(found)) if depth > 0 => {
                let piece = match other {
                    Event::Text(text) => text.to_string(),
                    Event::CData(text) => text.to_string(),
                    Event::GeneralRef(reference) => entity(reference),
                    _ => String::new(),
                };
                if let Some(child) = found.children.last_mut() {
                    child.text.push_str(&piece);
                }
            }
            _ => {}
        }
    }
}

fn entity(name: &str) -> String {
    let number = name.strip_prefix('#').and_then(|digits| match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => digits.parse().ok(),
    });
    match name {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        _ => number.and_then(char::from_u32).map(String::from).unwrap_or_default(),
    }
}

impl Section {
    fn text(&self, space: &str, local: &str) -> String {
        let values: Vec<&str> = self
            .children
            .iter()
            .filter(|child| child.space == space && child.local == local && !child.text.is_empty())
            .map(|child| child.text.as_str())
            .collect();
        values.join(", ")
    }

    /// Keeps the children `keep` says yes to, then adds new ones at the end.
    fn rebuild(&self, xml: &[u8], keep: impl Fn(&Child) -> bool, additions: &[String]) -> Vec<u8> {
        let mut inner = Vec::new();
        for child in self.children.iter().filter(|child| keep(child)) {
            inner.extend_from_slice(&xml[child.start..child.end]);
        }
        for addition in additions {
            inner.extend_from_slice(addition.as_bytes());
        }
        if self.self_closing {
            let head = &xml[..self.start - 2];
            return [head, b">", &inner, b"</", self.raw_name.as_bytes(), b">", &xml[self.start..]].concat();
        }
        [&xml[..self.start], &inner, &xml[self.end..]].concat()
    }

    fn apply(&self, xml: &[u8], names: &[Name], fields: &Fields) -> Vec<u8> {
        let edited: Vec<(&Name, &str)> =
            names.iter().filter_map(|name| fields.get(&name.field).map(|value| (name, value.trim()))).collect();
        let mut additions = Vec::new();
        for (name, value) in &edited {
            // OpenDocument has one element per keyword; the others use one for all.
            if name.space == ODF_META && name.field == Field::Keywords {
                additions.extend(value.split(',').map(str::trim).filter(|word| !word.is_empty()).map(|word| name.element(word)));
            } else if !value.is_empty() {
                additions.push(name.element(value));
            }
        }
        self.rebuild(xml, |child| !edited.iter().any(|(name, _)| child.space == name.space && child.local == name.local), &additions)
    }
}

impl Name {
    /// Declares the namespace on the element itself, which is always valid, even in files
    /// that declare prefixes per element and not on the root.
    fn element(&self, value: &str) -> String {
        // Control characters aren't allowed in XML and would make the document unreadable.
        let clean: String = value.chars().filter(|&c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        let value = quick_xml::escape::escape(&clean);
        let local = self.local;
        if self.prefix.is_empty() {
            return format!("<{local}>{value}</{local}>");
        }
        let (prefix, space) = (self.prefix, self.space);
        format!(r#"<{prefix}:{local} xmlns:{prefix}="{space}">{value}</{prefix}:{local}>"#)
    }
}

// ---- zip packages ----

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn package<'a>(data: &'a [u8], problem: &str) -> Result<Package<'a>, String> {
    ZipArchive::new(Cursor::new(data)).map_err(|_| problem.to_string())
}

fn part(package: &mut Package, name: &str) -> Option<Vec<u8>> {
    let file = package.by_name(name).ok()?;
    let mut content = Vec::new();
    file.take(LARGEST_PART + 1).read_to_end(&mut content).ok()?;
    (content.len() as u64 <= LARGEST_PART).then_some(content)
}

/// Replaces some parts and copies every other one byte for byte, in the same order (an
/// OpenDocument file must start with its uncompressed "mimetype" part).
fn rewrite(mut package: Package, replacements: &BTreeMap<&str, Vec<u8>>) -> Result<Vec<u8>, String> {
    let failed = |_| "couldn’t rebuild the document".to_string();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..package.len() {
        let file = package.by_index_raw(index).map_err(failed)?;
        let name = file.name().map_err(failed)?.into_owned();
        match replacements.get(name.as_str()) {
            None => writer.raw_copy_file(file).map_err(failed)?,
            Some(content) => {
                let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                writer.start_file(name.as_str(), options).map_err(failed)?;
                writer.write_all(content).map_err(|_| "couldn’t rebuild the document")?;
            }
        }
    }
    Ok(writer.finish().map_err(failed)?.into_inner())
}

const NOT_OFFICE: &str = "this file isn’t a valid Office document";
const NOT_ODF: &str = "this file isn’t a valid OpenDocument file";

fn read_office(data: &[u8]) -> Result<Metadata, String> {
    let mut package = package(data, NOT_OFFICE)?;
    let mut result = Metadata { format: "Office document properties", ..Metadata::default() };
    let mut info = |label, value: String| {
        if !value.is_empty() {
            result.info.push((label, value));
        }
    };
    let app = part(&mut package, APP_PART).and_then(|xml| find_section(&xml, APP, "Properties").ok());
    let core = part(&mut package, CORE_PART).and_then(|xml| find_section(&xml, CORE, "coreProperties").ok());
    if let Some(app) = &app {
        info("Created with", app.text(APP, "Application"));
    }
    if let Some(core) = &core {
        info("Created", core.text(TERMS, "created"));
        info("Last saved", core.text(TERMS, "modified"));
        info("Revision", core.text(CORE, "revision"));
        result.fields.extend(CORE_FIELDS.iter().map(|name| (name.field, core.text(name.space, name.local))));
    }
    if let Some(app) = &app {
        let mut info = |label, value: String| {
            if !value.is_empty() {
                result.info.push((label, value));
            }
        };
        info("Template", app.text(APP, "Template"));
        info("Editing time (min)", app.text(APP, "TotalTime"));
        result.fields.extend(APP_FIELDS.iter().map(|name| (name.field, app.text(name.space, name.local))));
    }
    if let Some(custom) = part(&mut package, CUSTOM_PART) {
        let count = String::from_utf8_lossy(&custom).matches("<property ").count();
        if count > 0 {
            result.info.push(("Custom properties", count.to_string()));
        }
    }
    result.supported = !result.fields.is_empty();
    if !result.supported {
        result.notes.push("This document has no properties section to edit.");
    }
    result.notes.push("Names inside comments and tracked changes are part of the document body and aren’t changed here.");
    Ok(result)
}

fn edit_office(data: &[u8], edit: Edit) -> Result<Vec<u8>, String> {
    let mut package = package(data, NOT_OFFICE)?;
    let mut replacements = BTreeMap::new();
    if let Some(xml) = part(&mut package, CORE_PART) {
        let section = find_section(&xml, CORE, "coreProperties")?;
        let updated = match edit {
            Edit::Set(fields) => section.apply(&xml, CORE_FIELDS, fields),
            Edit::RemoveAll => section.rebuild(&xml, |_| false, &[]),
        };
        replacements.insert(CORE_PART, updated);
    }
    if let Some(xml) = part(&mut package, APP_PART) {
        let section = find_section(&xml, APP, "Properties")?;
        let updated = match edit {
            Edit::Set(fields) => section.apply(&xml, APP_FIELDS, fields),
            // Word and page counts are harmless and some programs expect them.
            Edit::RemoveAll => {
                let identifying = ["Company", "Manager", "Template", "HyperlinkBase", "TotalTime", "Application", "AppVersion"];
                section.rebuild(&xml, |child| !identifying.contains(&child.local.as_str()), &[])
            }
        };
        replacements.insert(APP_PART, updated);
    }
    if matches!(edit, Edit::RemoveAll) && part(&mut package, CUSTOM_PART).is_some() {
        replacements.insert(CUSTOM_PART, EMPTY_CUSTOM.into());
    }
    if replacements.is_empty() {
        return Err("this document has no properties section".into());
    }
    rewrite(package, &replacements)
}

fn read_open_document(data: &[u8]) -> Result<Metadata, String> {
    let mut package = package(data, NOT_ODF)?;
    let mut result = Metadata { format: "OpenDocument properties", ..Metadata::default() };
    let Some(xml) = part(&mut package, ODF_PART) else {
        result.notes.push("This document has no properties section to edit.");
        return Ok(result);
    };
    let section = find_section(&xml, ODF_OFFICE, "meta")?;
    result.supported = true;
    result.fields = ODF_FIELDS.iter().map(|name| (name.field, section.text(name.space, name.local))).collect();
    for (label, space, local) in [
        ("Created with", ODF_META, "generator"),
        ("Created", ODF_META, "creation-date"),
        ("Last saved", DC, "date"),
        ("Revision", ODF_META, "editing-cycles"),
    ] {
        let value = section.text(space, local);
        if !value.is_empty() {
            result.info.push((label, value));
        }
    }
    Ok(result)
}

fn edit_open_document(data: &[u8], edit: Edit) -> Result<Vec<u8>, String> {
    let mut package = package(data, NOT_ODF)?;
    let xml = part(&mut package, ODF_PART).ok_or("this document has no properties section")?;
    let section = find_section(&xml, ODF_OFFICE, "meta")?;
    let updated = match edit {
        Edit::Set(fields) => section.apply(&xml, ODF_FIELDS, fields),
        Edit::RemoveAll => section.rebuild(&xml, |child| child.space == ODF_META && child.local == "document-statistic", &[]),
    };
    rewrite(package, &BTreeMap::from([(ODF_PART, updated)]))
}

// ---- PDF ----

fn load_pdf(data: &[u8]) -> Result<lopdf::Document, String> {
    let problem = "couldn’t read this PDF (it may be encrypted or damaged)";
    let document = lopdf::Document::load_mem(data).map_err(|_| problem)?;
    if document.is_encrypted() || document.trailer.has(b"Encrypt") {
        return Err(problem.into());
    }
    Ok(document)
}

/// The Info dictionary can sit in the trailer itself or, usually, be an object of its own.
fn info_dictionary(document: &lopdf::Document) -> Option<&lopdf::Dictionary> {
    let info = document.trailer.get(b"Info").ok()?;
    document.dereference(info).ok()?.1.as_dict().ok()
}

fn has_xmp(document: &lopdf::Document) -> bool {
    document.catalog().is_ok_and(|catalog| catalog.has(b"Metadata"))
}

fn read_pdf(data: &[u8]) -> Result<Metadata, String> {
    let document = load_pdf(data)?;
    let mut result = Metadata { supported: true, format: "PDF document info", ..Metadata::default() };
    let info = info_dictionary(&document);
    let text = |key: &[u8]| -> String {
        info.and_then(|info| info.get(key).ok())
            .and_then(|value| document.dereference(value).ok())
            .and_then(|(_, value)| lopdf::decode_text_string(value).ok())
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    };
    result.fields = PDF_FIELDS.iter().map(|(field, key)| (*field, text(key))).collect();
    let details: [(&str, &[u8]); 4] =
        [("Created with", b"Creator"), ("PDF producer", b"Producer"), ("Created", b"CreationDate"), ("Last saved", b"ModDate")];
    result.info = details.iter().map(|(label, key)| (*label, text(key))).filter(|(_, value)| !value.is_empty()).collect();
    if has_xmp(&document) {
        result.info.push(("XMP metadata", "present".into()));
        result.notes.push("Saving removes the PDF’s XMP metadata copy so readers don’t show the old values.");
    }
    Ok(result)
}

fn edit_pdf(data: &[u8], edit: Edit) -> Result<Vec<u8>, String> {
    let mut document = load_pdf(data)?;
    let mut info = info_dictionary(&document).cloned().unwrap_or_default();
    match edit {
        Edit::Set(fields) => {
            for (field, key) in PDF_FIELDS {
                match fields.get(field).map(|value| value.trim()) {
                    None => {}
                    Some("") => {
                        info.remove(key);
                    }
                    Some(value) => info.set(*key, lopdf::text_string(value)),
                }
            }
        }
        Edit::RemoveAll => {
            info = lopdf::Dictionary::new();
            // Pages and pictures can carry their own XMP copies.
            for object in document.objects.values_mut() {
                match object {
                    lopdf::Object::Dictionary(dictionary) => {
                        dictionary.remove(b"Metadata");
                    }
                    lopdf::Object::Stream(stream) => {
                        stream.dict.remove(b"Metadata");
                    }
                    _ => {}
                }
            }
        }
    }
    // The XMP copy repeats these fields, and some readers would show its old values.
    if let Ok(catalog) = document.catalog_mut() {
        catalog.remove(b"Metadata");
    }
    let info = document.add_object(info);
    document.trailer.set("Info", info);
    // The old Info and XMP objects are unreferenced now. Drop them so they aren't saved.
    document.prune_objects();
    let mut output = Vec::new();
    document.save_to(&mut output).map_err(|error| format!("couldn’t save the PDF: {error}"))?;
    Ok(output)
}
