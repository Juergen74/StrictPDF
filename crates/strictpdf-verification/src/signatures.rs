//! Digital signatures (ISO 32000-1 §12.8): the Catalog's permissions
//! dictionary, and the signature dictionaries of signature fields with
//! where their `/Contents` string sits in the file and what its PKCS #7
//! data holds.
//!
//! Signatures are found as veraPDF finds them: the `/V` dictionary of
//! every field of the interactive form whose field type, own or
//! inherited, is `/Sig`.

mod pkcs;

use std::collections::HashSet;

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CatalogError, Deref, Document, Field, Location, ObjectOrigin, ValueRef};
use strictpdf_parser::{Dictionary, Value, ValueKind};

pub use pkcs::PkcsData;

use crate::{Facts, Observation};

/// Deepest field nesting followed.
const FIELD_DEPTH: usize = 64;

/// The Catalog's `/Perms` dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionsFact {
    /// Its keys, in order.
    pub keys: Vec<Vec<u8>>,
}

/// Where a signature's `/ByteRange` should point when it covers the
/// whole revision that holds the signature, as veraPDF computes it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExpectedByteRange {
    /// `range` is `[0, start of the /Contents string, end of the string,
    /// length from there to the end of the revision's %%EOF and up to one
    /// end-of-line marker]`. `end_of_line` counts the bytes of that marker
    /// (0 to 2); `at_file_end` is true when nothing follows it.
    Located {
        range: [u64; 4],
        end_of_line: u64,
        at_file_end: bool,
    },
    /// The signature dictionary has no `/Contents` string.
    NoContents,
    /// The `/Contents` string is in an object stream, so it has no place
    /// in the file.
    Compressed,
}

/// The signature dictionary of a signature field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureFact {
    /// The signature dictionary; `None` when it is direct.
    pub object: Option<ObjRef>,
    /// The first four entries of `/ByteRange`, when it is an array of at
    /// least four integers.
    pub byte_range: Option<[i64; 4]>,
    pub expected: ExpectedByteRange,
    /// The PKCS #7 data of `/Contents`, when it is a string.
    pub contents: Option<PkcsData>,
    /// The keys of each dictionary in `/Reference` (signature reference
    /// dictionaries), in order.
    pub references: Vec<Vec<Vec<u8>>>,
}

#[derive(Debug)]
pub(crate) struct SignatureFacts {
    pub permissions: Facts<PermissionsFact>,
    pub signatures: Facts<SignatureFact>,
}

/// The first gap of a family.
#[derive(Default)]
struct Gap(Option<IncompleteReason>);

impl Gap {
    fn note(&mut self, reason: IncompleteReason) {
        self.0.get_or_insert(reason);
    }

    fn facts<T>(self, observations: Vec<Observation<T>>) -> Facts<T> {
        Facts {
            observations,
            completeness: self
                .0
                .map_or(Completeness::Complete, Completeness::Incomplete),
        }
    }
}

/// Reads `key` through references: `None` when absent or null, or when
/// it could not be read (the gap is noted).
fn read<'v>(
    document: &Document<'_>,
    dictionary: &'v Dictionary,
    key: &[u8],
    origin: ObjectOrigin,
    gap: &mut Gap,
    budget: &mut WorkBudget,
) -> Option<ValueRef<'v>> {
    match document.field(dictionary, key, budget) {
        Field::Present(_, Deref::Value(value)) => Some(value),
        Field::Absent | Field::Present(_, Deref::Null(_)) => None,
        Field::Duplicate(first, _) => {
            gap.note(IncompleteReason::Malformed {
                at: origin.provenance_of(first.key_span),
                detail: "dictionary key given twice",
            });
            None
        }
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
            gap.note(reason);
            None
        }
        _ => {
            gap.note(IncompleteReason::Unsupported {
                feature: "unknown field outcome",
            });
            None
        }
    }
}

fn dictionary_of<'v>(value: &'v ValueRef<'_>) -> Option<&'v Dictionary> {
    value
        .value()
        .as_dictionary()
        .filter(|_| value.object().is_none_or(|o| o.stream.is_none()))
}

fn origin_of(value: &ValueRef<'_>, container: ObjectOrigin) -> ObjectOrigin {
    value.object().map_or(container, |o| o.origin)
}

fn provenance(value: &ValueRef<'_>, container: ObjectOrigin) -> Provenance {
    match value.object() {
        Some(object) => object.origin.provenance(),
        None => container.provenance_of(value.value().span),
    }
}

fn keys(dictionary: &Dictionary) -> Vec<Vec<u8>> {
    dictionary.iter().map(|e| e.key.clone()).collect()
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> SignatureFacts {
    let unknown = |reason: IncompleteReason| SignatureFacts {
        permissions: Facts::unknown(reason.clone()),
        signatures: Facts::unknown(reason),
    };
    let catalog = match document.catalog(budget) {
        Ok(catalog) => catalog,
        Err(CatalogError::Incomplete(reason)) => return unknown(reason),
        Err(_) => {
            return unknown(IncompleteReason::Malformed {
                at: Provenance::default(),
                detail: "document has no usable Catalog",
            });
        }
    };
    let origin = catalog.object.origin;
    let dictionary = catalog.dictionary();

    let mut permissions_gap = Gap::default();
    let mut permissions = Vec::new();
    if let Some(perms) = read(
        document,
        dictionary,
        b"Perms",
        origin,
        &mut permissions_gap,
        budget,
    ) && let Some(entries) = dictionary_of(&perms)
    {
        permissions.push(Observation {
            fact: PermissionsFact {
                keys: keys(entries),
            },
            provenance: provenance(&perms, origin),
        });
    }

    let mut walker = Walker {
        document,
        gap: Gap::default(),
        seen_fields: HashSet::new(),
        seen_signatures: HashSet::new(),
        signatures: Vec::new(),
    };
    if let Some(form) = read(
        document,
        dictionary,
        b"AcroForm",
        origin,
        &mut walker.gap,
        budget,
    ) && let Some(form_dictionary) = dictionary_of(&form)
    {
        let form_origin = origin_of(&form, origin);
        if let Some(fields) = read(
            document,
            form_dictionary,
            b"Fields",
            form_origin,
            &mut walker.gap,
            budget,
        ) && let Some(items) = fields.value().as_array()
        {
            let fields_origin = origin_of(&fields, form_origin);
            for item in items {
                walker.field(item, fields_origin, None, 0, true, budget);
            }
        }
    }
    SignatureFacts {
        permissions: permissions_gap.facts(permissions),
        signatures: walker.gap.facts(walker.signatures),
    }
}

struct Walker<'d, 'a> {
    document: &'d Document<'a>,
    gap: Gap,
    seen_fields: HashSet<ObjRef>,
    seen_signatures: HashSet<ObjRef>,
    signatures: Vec<Observation<SignatureFact>>,
}

impl Walker<'_, '_> {
    /// A field and its descendant fields; `inherited` is the parent's
    /// field type. Fields below the top need `/T`.
    fn field(
        &mut self,
        value: &Value,
        container: ObjectOrigin,
        inherited: Option<&[u8]>,
        depth: usize,
        top: bool,
        budget: &mut WorkBudget,
    ) {
        let field = match self.document.deref(value, budget) {
            Deref::Value(field) => field,
            Deref::Incomplete(reason) => return self.gap.note(reason),
            _ => return,
        };
        let Some(dictionary) = dictionary_of(&field) else {
            return;
        };
        if !top && !dictionary.iter().any(|e| e.key == b"T") {
            return;
        }
        if let Some(object) = field.object()
            && !self.seen_fields.insert(object.origin.id)
        {
            return;
        }
        let origin = origin_of(&field, container);
        if depth >= FIELD_DEPTH {
            return self.gap.note(IncompleteReason::Malformed {
                at: origin.provenance(),
                detail: "field tree too deep",
            });
        }
        let own = read(
            self.document,
            dictionary,
            b"FT",
            origin,
            &mut self.gap,
            budget,
        )
        .and_then(|v| v.value().as_name().map(<[u8]>::to_vec));
        let field_type = own.as_deref().or(inherited);
        if field_type == Some(b"Sig") {
            self.signature_of(dictionary, origin, budget);
        }
        let field_type = field_type.map(<[u8]>::to_vec);
        let Some(kids) = read(
            self.document,
            dictionary,
            b"Kids",
            origin,
            &mut self.gap,
            budget,
        ) else {
            return;
        };
        let Some(items) = kids.value().as_array() else {
            return;
        };
        let kids_origin = origin_of(&kids, origin);
        for item in items {
            self.field(
                item,
                kids_origin,
                field_type.as_deref(),
                depth + 1,
                false,
                budget,
            );
        }
    }

    /// The field's own `/V`, when it is a dictionary.
    fn signature_of(&mut self, field: &Dictionary, origin: ObjectOrigin, budget: &mut WorkBudget) {
        let Some(value) = read(self.document, field, b"V", origin, &mut self.gap, budget) else {
            return;
        };
        let Some(dictionary) = dictionary_of(&value) else {
            return;
        };
        let object = value.object().map(|o| o.origin.id);
        if let Some(object) = object
            && !self.seen_signatures.insert(object)
        {
            return;
        }
        let at = provenance(&value, origin);
        let origin = origin_of(&value, origin);
        let byte_range = read(
            self.document,
            dictionary,
            b"ByteRange",
            origin,
            &mut self.gap,
            budget,
        )
        .and_then(|range| {
            let items = range.value().as_array()?;
            let mut out = [0i64; 4];
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = self.document.deref(item, budget).value()?.as_integer()?;
            }
            (items.len() >= 4).then_some(out)
        });
        let contents = match dictionary.get(b"Contents") {
            strictpdf_parser::Lookup::Unique(entry) => Some(entry.value.clone()),
            _ => None,
        };
        let (expected, data) = match contents {
            Some(contents) => self.contents(&contents, origin, budget),
            None => (ExpectedByteRange::NoContents, None),
        };
        let mut references = Vec::new();
        if let Some(reference) = read(
            self.document,
            dictionary,
            b"Reference",
            origin,
            &mut self.gap,
            budget,
        ) && let Some(items) = reference.value().as_array()
        {
            for item in items {
                match self.document.deref(item, budget) {
                    Deref::Value(v) => {
                        if let Some(d) = dictionary_of(&v) {
                            references.push(keys(d));
                        }
                    }
                    Deref::Incomplete(reason) => self.gap.note(reason),
                    _ => {}
                }
            }
        }
        self.signatures.push(Observation {
            fact: SignatureFact {
                object,
                byte_range,
                expected,
                contents: data,
                references,
            },
            provenance: at,
        });
    }

    /// Where the `/Contents` string is, and its PKCS #7 data.
    fn contents(
        &mut self,
        value: &Value,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> (ExpectedByteRange, Option<PkcsData>) {
        let resolved = match self.document.deref(value, budget) {
            Deref::Value(v) => v,
            Deref::Incomplete(reason) => {
                self.gap.note(reason);
                return (ExpectedByteRange::NoContents, None);
            }
            _ => return (ExpectedByteRange::NoContents, None),
        };
        let ValueKind::String(string) = &resolved.value().kind else {
            return (ExpectedByteRange::NoContents, None);
        };
        let data = Some(pkcs::read(&string.bytes));
        let location = resolved
            .object()
            .map_or(origin.location, |o| o.origin.location);
        let Location::File { .. } = location else {
            return (ExpectedByteRange::Compressed, data);
        };
        let span = resolved.value().span;
        (expected(self.document, span.start, span.end), data)
    }
}

/// The byte range that covers the revision holding a `/Contents` string
/// at `start..end`: up to the `%%EOF` of the first revision whose
/// `startxref` offset lies after the string, and up to one end-of-line
/// marker after it; the end of the file when there is none.
fn expected(document: &Document<'_>, start: usize, end: usize) -> ExpectedByteRange {
    let input = document.input();
    let revision = document
        .inventory()
        .revisions
        .iter()
        .filter(|r| r.footer.xref_offset > end)
        .min_by_key(|r| r.footer.xref_offset);
    let (stop, end_of_line) = match revision {
        Some(revision) => {
            let eof = revision.footer.eof.end;
            let marker = match input.get(eof..) {
                Some([b'\r', b'\n', ..]) => 2,
                Some([b'\r' | b'\n', ..]) => 1,
                _ => 0,
            };
            (eof + marker, marker)
        }
        None => (input.len(), 0),
    };
    let wide = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    ExpectedByteRange::Located {
        range: [0, wide(start), wide(end), wide(stop.saturating_sub(end))],
        end_of_line: wide(end_of_line),
        at_file_end: stop >= input.len(),
    }
}
