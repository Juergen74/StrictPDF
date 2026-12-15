//! File specifications and embedded files (ISO 32000-1 §7.11,
//! ISO 19005-3 §6.8).
//!
//! Every object reachable from the trailer's `/Root` and `/Info` is
//! visited once, with the direct values inside it. A file specification
//! is a dictionary with `/Type /Filespec`, or a value of the Catalog's
//! `/EmbeddedFiles` name tree (veraPDF treats both as file
//! specifications). It is associated when some reachable `/AF` array
//! refers to it; veraPDF looks for `/AF` on the Catalog, structure
//! elements, pages, annotations, XObjects and marked content, which is
//! nearly every place `/AF` can be, so every `/AF` array counts here.

use std::collections::{HashSet, VecDeque};

use strictpdf_core::{
    BudgetKind, ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget,
};
use strictpdf_document::{
    CatalogError, Deref, Document, Field, ObjectOrigin, Resolution, ValueRef,
};
use strictpdf_parser::{Dictionary, Lookup, Value, ValueKind};

use crate::{Facts, NameEntry, Observation};

/// Deepest nesting of direct values followed inside one object.
const VALUE_DEPTH: usize = 256;
/// Deepest name tree followed.
const TREE_DEPTH: usize = 64;

/// One file specification dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSpecFact {
    /// The file specification object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    /// A value of the Catalog's `/EmbeddedFiles` name tree.
    pub in_embedded_files: bool,
    /// The dictionary has an `/EF` key.
    pub has_embedded_file: bool,
    /// `/F` is a string.
    pub has_file_name: bool,
    /// `/UF` is a string.
    pub has_unicode_file_name: bool,
    /// `/AFRelationship`.
    pub relationship: NameEntry,
    /// An indirect file specification that some `/AF` array refers to.
    pub associated: bool,
}

/// One embedded file stream: a stream value of a file specification's
/// `/EF` dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFileFact {
    pub stream: ObjRef,
    /// The stream's `/Subtype` (a MIME type).
    pub subtype: NameEntry,
    /// The stream's `/Params`.
    pub params: EmbeddedFileParams,
}

/// The `/Params` of an embedded file stream (ISO 32000-1 Table 45). ISO
/// 19005-3 Annex E.1: when present, a dictionary with at least a
/// `/ModDate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EmbeddedFileParams {
    /// No `/Params`, or `null`.
    Absent,
    /// `/Params` is not a dictionary.
    NotADictionary,
    /// A dictionary without `/ModDate` (or with `null`).
    NoModDate,
    /// `/ModDate` is not a string.
    ModDateNotAString,
    /// `/ModDate` is a string.
    ModDate,
}

#[derive(Debug)]
pub(crate) struct FileFacts {
    pub specs: Facts<FileSpecFact>,
    pub embedded: Facts<EmbeddedFileFact>,
}

struct Stop;

struct Collector<'d, 'a> {
    document: &'d Document<'a>,
    queue: VecDeque<ObjRef>,
    visited: HashSet<ObjRef>,
    tree_objects: HashSet<ObjRef>,
    tree_direct: HashSet<(ObjRef, ByteSpan)>,
    associated: HashSet<ObjRef>,
    specs: Vec<Observation<FileSpecFact>>,
    embedded: Vec<Observation<EmbeddedFileFact>>,
    streams: HashSet<ObjRef>,
    gap: Option<IncompleteReason>,
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> FileFacts {
    let mut collector = Collector {
        document,
        queue: VecDeque::new(),
        visited: HashSet::new(),
        tree_objects: HashSet::new(),
        tree_direct: HashSet::new(),
        associated: HashSet::new(),
        specs: Vec::new(),
        embedded: Vec::new(),
        streams: HashSet::new(),
        gap: None,
    };
    let _ = collector.walk(budget);
    let mut specs = collector.specs;
    for spec in &mut specs {
        spec.fact.associated = spec
            .fact
            .object
            .is_some_and(|o| collector.associated.contains(&o));
    }
    let completeness = collector
        .gap
        .map_or(Completeness::Complete, Completeness::Incomplete);
    FileFacts {
        specs: Facts {
            observations: specs,
            completeness: completeness.clone(),
        },
        embedded: Facts {
            observations: collector.embedded,
            completeness,
        },
    }
}

impl Collector<'_, '_> {
    /// Records a gap; budget exhaustion stops the walk.
    fn gap(&mut self, reason: IncompleteReason) -> Result<(), Stop> {
        let stop = matches!(reason, IncompleteReason::BudgetExhausted { .. });
        self.gap.get_or_insert(reason);
        if stop { Err(Stop) } else { Ok(()) }
    }

    fn charge(&mut self, budget: &mut WorkBudget) -> Result<(), Stop> {
        match budget.charge(BudgetKind::Work, 1) {
            Ok(()) => Ok(()),
            Err(e) => self.gap(IncompleteReason::BudgetExhausted { resource: e.kind }),
        }
    }

    fn walk(&mut self, budget: &mut WorkBudget) -> Result<(), Stop> {
        let document = self.document;
        match document.catalog(budget) {
            Ok(catalog) => {
                self.embedded_files_tree(catalog.dictionary(), catalog.object.origin, budget)?;
            }
            Err(CatalogError::Incomplete(reason)) => return self.gap(reason),
            Err(_) => {
                return self.gap(IncompleteReason::Malformed {
                    at: Provenance::default(),
                    detail: "document has no usable Catalog",
                });
            }
        }
        let trailer = document.trailer();
        for field in [&trailer.root, &trailer.info] {
            if let Some(reference) = field.value().and_then(Value::as_reference)
                && self.visited.insert(reference)
            {
                self.queue.push_back(reference);
            }
        }
        while let Some(reference) = self.queue.pop_front() {
            self.charge(budget)?;
            let object = match document.resolve(reference, budget) {
                Resolution::Object(object) => object,
                Resolution::Incomplete(reason) => {
                    self.gap(reason)?;
                    continue;
                }
                _ => continue,
            };
            self.value(&object.body, object.origin, true, 0, budget)?;
        }
        Ok(())
    }

    /// Visits a value of the object `origin`; `top` for its body.
    fn value(
        &mut self,
        value: &Value,
        origin: ObjectOrigin,
        top: bool,
        depth: usize,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        if depth > VALUE_DEPTH {
            return self.gap(IncompleteReason::Malformed {
                at: origin.provenance_of(value.span),
                detail: "values nested too deeply",
            });
        }
        match &value.kind {
            ValueKind::Reference(reference) if self.visited.insert(*reference) => {
                self.queue.push_back(*reference);
            }
            ValueKind::Array(items) => {
                for item in items {
                    self.value(item, origin, false, depth + 1, budget)?;
                }
            }
            ValueKind::Dictionary(dictionary) => {
                self.dictionary(dictionary, value.span, origin, top, budget)?;
                for entry in dictionary.iter() {
                    self.value(&entry.value, origin, false, depth + 1, budget)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn dictionary(
        &mut self,
        dictionary: &Dictionary,
        span: ByteSpan,
        origin: ObjectOrigin,
        top: bool,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        if let Lookup::Unique(af) = dictionary.get(b"AF") {
            match self.document.deref(&af.value, budget) {
                Deref::Value(array) => {
                    for item in array.value().as_array().unwrap_or_default() {
                        if let Some(reference) = item.as_reference() {
                            self.associated.insert(reference);
                        }
                    }
                }
                Deref::Incomplete(reason) => self.gap(reason)?,
                _ => {}
            }
        }
        let typed = matches!(dictionary.get(b"Type"), Lookup::Unique(e) if e.value.as_name() == Some(b"Filespec".as_slice()));
        let in_tree = if top {
            self.tree_objects.contains(&origin.id)
        } else {
            self.tree_direct.contains(&(origin.id, span))
        };
        if !typed && !in_tree {
            return Ok(());
        }
        let Some(fact) = self.file_spec(dictionary, origin, budget)? else {
            return Ok(());
        };
        self.specs.push(Observation {
            fact: FileSpecFact {
                object: top.then_some(origin.id),
                in_embedded_files: in_tree,
                ..fact
            },
            provenance: if top {
                origin.provenance()
            } else {
                origin.provenance_of(span)
            },
        });
        Ok(())
    }

    /// Reads `key`: `Ok(None)` absent or null, `Err(())` a gap.
    fn read<'v>(
        &mut self,
        dictionary: &'v Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Result<Option<ValueRef<'v>>, ()>, Stop> {
        Ok(match self.document.field(dictionary, key, budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => Ok(None),
            Field::Present(_, Deref::Value(value)) => Ok(Some(value)),
            Field::Duplicate(first, _) => {
                self.gap(IncompleteReason::Malformed {
                    at: origin.provenance_of(first.key_span),
                    detail: "dictionary key given twice",
                })?;
                Err(())
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap(reason)?;
                Err(())
            }
            _ => {
                self.gap(IncompleteReason::Unsupported {
                    feature: "unknown field outcome",
                })?;
                Err(())
            }
        })
    }

    /// The file specification's entries, and its embedded files.
    fn file_spec(
        &mut self,
        dictionary: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<FileSpecFact>, Stop> {
        let string = |value: &Option<ValueRef<'_>>| {
            value
                .as_ref()
                .is_some_and(|v| matches!(v.value().kind, ValueKind::String(_)))
        };
        let Ok(f) = self.read(dictionary, b"F", origin, budget)? else {
            return Ok(None);
        };
        let Ok(uf) = self.read(dictionary, b"UF", origin, budget)? else {
            return Ok(None);
        };
        let relationship = match self.read(dictionary, b"AFRelationship", origin, budget)? {
            Ok(None) => NameEntry::Absent,
            Ok(Some(value)) => value
                .value()
                .as_name()
                .map_or(NameEntry::Malformed, |n| NameEntry::Name(n.to_vec())),
            Err(()) => return Ok(None),
        };
        let has_embedded_file = !matches!(dictionary.get(b"EF"), Lookup::Missing);
        if let Ok(Some(ef)) = self.read(dictionary, b"EF", origin, budget)?
            && let Some(files) = ef.value().as_dictionary()
        {
            for entry in files.iter() {
                self.embedded_file(&entry.value, budget)?;
            }
        }
        Ok(Some(FileSpecFact {
            object: None,
            in_embedded_files: false,
            has_embedded_file,
            has_file_name: string(&f),
            has_unicode_file_name: string(&uf),
            relationship,
            associated: false,
        }))
    }

    fn embedded_file(&mut self, value: &Value, budget: &mut WorkBudget) -> Result<(), Stop> {
        let stream = match self.document.deref(value, budget) {
            Deref::Value(v) => match v.object() {
                Some(object) if object.stream.is_some() => std::sync::Arc::clone(object),
                _ => return Ok(()),
            },
            Deref::Incomplete(reason) => return self.gap(reason),
            _ => return Ok(()),
        };
        if !self.streams.insert(stream.origin.id) {
            return Ok(());
        }
        let Some(dictionary) = stream.body.as_dictionary() else {
            return Ok(());
        };
        let subtype = match self.read(dictionary, b"Subtype", stream.origin, budget)? {
            Ok(None) => NameEntry::Absent,
            Ok(Some(value)) => value
                .value()
                .as_name()
                .map_or(NameEntry::Malformed, |n| NameEntry::Name(n.to_vec())),
            Err(()) => return Ok(()),
        };
        let params = match self.read(dictionary, b"Params", stream.origin, budget)? {
            Ok(None) => EmbeddedFileParams::Absent,
            Ok(Some(value)) => match value.value().as_dictionary() {
                None => EmbeddedFileParams::NotADictionary,
                Some(params) => {
                    let origin = value.object().map_or(stream.origin, |o| o.origin);
                    match self.read(params, b"ModDate", origin, budget)? {
                        Ok(None) => EmbeddedFileParams::NoModDate,
                        Ok(Some(date)) => {
                            if matches!(date.value().kind, ValueKind::String(_)) {
                                EmbeddedFileParams::ModDate
                            } else {
                                EmbeddedFileParams::ModDateNotAString
                            }
                        }
                        Err(()) => return Ok(()),
                    }
                }
            },
            Err(()) => return Ok(()),
        };
        self.embedded.push(Observation {
            fact: EmbeddedFileFact {
                stream: stream.origin.id,
                subtype,
                params,
            },
            provenance: stream.origin.provenance(),
        });
        Ok(())
    }

    /// Marks the values of the Catalog's `/Names /EmbeddedFiles` tree.
    fn embedded_files_tree(
        &mut self,
        catalog: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let Ok(Some(names)) = self.read(catalog, b"Names", origin, budget)? else {
            return Ok(());
        };
        let Some(names_dictionary) = names.value().as_dictionary() else {
            return Ok(());
        };
        let names_origin = names.object().map_or(origin, |o| o.origin);
        let Ok(Some(root)) = self.read(names_dictionary, b"EmbeddedFiles", names_origin, budget)?
        else {
            return Ok(());
        };
        let root_origin = root.object().map_or(names_origin, |o| o.origin);
        let mut seen = HashSet::new();
        self.tree_node(&root, root_origin, 0, &mut seen, budget)
    }

    fn tree_node(
        &mut self,
        node: &ValueRef<'_>,
        origin: ObjectOrigin,
        depth: usize,
        seen: &mut HashSet<ObjRef>,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        self.charge(budget)?;
        if let Some(object) = node.object()
            && !seen.insert(object.origin.id)
        {
            return Ok(());
        }
        if depth > TREE_DEPTH {
            return self.gap(IncompleteReason::Malformed {
                at: origin.provenance(),
                detail: "EmbeddedFiles name tree too deep",
            });
        }
        let Some(dictionary) = node.value().as_dictionary() else {
            return Ok(());
        };
        if let Ok(Some(names)) = self.read(dictionary, b"Names", origin, budget)? {
            let names_origin = names.object().map_or(origin, |o| o.origin);
            for pair in names.value().as_array().unwrap_or_default().chunks(2) {
                let [_, value] = pair else {
                    continue;
                };
                match &value.kind {
                    ValueKind::Reference(reference) => {
                        self.tree_objects.insert(*reference);
                    }
                    ValueKind::Dictionary(_) => {
                        self.tree_direct.insert((names_origin.id, value.span));
                    }
                    _ => {}
                }
            }
        }
        if let Ok(Some(kids)) = self.read(dictionary, b"Kids", origin, budget)? {
            let kids_origin = kids.object().map_or(origin, |o| o.origin);
            for kid in kids.value().as_array().unwrap_or_default() {
                match self.document.deref(kid, budget) {
                    Deref::Value(kid) => {
                        let kid_origin = kid.object().map_or(kids_origin, |o| o.origin);
                        self.tree_node(&kid, kid_origin, depth + 1, seen, budget)?;
                    }
                    Deref::Incomplete(reason) => self.gap(reason)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
