//! The document Catalog (ISO 32000-1 §7.7.2).

use std::sync::Arc;

use strictpdf_core::{ByteSpan, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_parser::{Dictionary, ValueKind};

use crate::{Deref, Document, Field, NullCause, ObjectOrigin, ResolvedObject, TrailerField};

/// What the Catalog's `/Type` entry says. The Catalog is returned whatever
/// it says, so that a wrong `/Type` is a problem, not a dead end.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CatalogType {
    /// `/Type /Catalog`, written directly or through a reference (allowed by
    /// §7.3.10; the 0.8 reference wrongly rejected the indirect form).
    Catalog,
    /// No `/Type` key, or a null value.
    Missing,
    /// A name other than `Catalog`.
    OtherName(Vec<u8>),
    /// A value that is not a name, at this span of the value's object.
    NotAName(ByteSpan),
    Duplicate,
    Incomplete(IncompleteReason),
}

/// Why there is no Catalog to work with.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CatalogError {
    /// The effective trailer has no `/Root`.
    RootAbsent,
    /// The trailer that provides `/Root` has it more than once.
    RootDuplicate,
    /// `/Root` is not an indirect reference.
    RootNotReference,
    /// `/Root` refers to nothing (free, missing or wrong generation).
    RootNull(NullCause),
    /// The object `/Root` refers to is a stream or not a dictionary.
    NotADictionary(ObjectOrigin),
    Incomplete(IncompleteReason),
}

/// The Catalog dictionary of the selected revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub reference: ObjRef,
    pub object: Arc<ResolvedObject>,
    pub kind: CatalogType,
}

impl Catalog {
    pub fn dictionary(&self) -> &Dictionary {
        // Construction guarantees a dictionary body.
        static EMPTY: Dictionary = Dictionary {
            entries: Vec::new(),
        };
        self.object.body.as_dictionary().unwrap_or(&EMPTY)
    }
}

impl Document<'_> {
    /// The Catalog that the effective trailer's `/Root` points to.
    pub fn catalog(&self, budget: &mut WorkBudget) -> Result<Catalog, CatalogError> {
        let entry = match &self.trailer.root {
            TrailerField::Absent => return Err(CatalogError::RootAbsent),
            TrailerField::Duplicate { .. } => return Err(CatalogError::RootDuplicate),
            TrailerField::Present(entry) => entry,
        };
        let Some(reference) = entry.value.as_reference() else {
            return Err(CatalogError::RootNotReference);
        };
        let object = match self.deref(&entry.value, budget) {
            Deref::Value(value) => match value.object() {
                Some(object) => Arc::clone(object),
                None => return Err(CatalogError::RootNotReference),
            },
            Deref::Null(cause) => return Err(CatalogError::RootNull(cause)),
            Deref::Incomplete(reason) => return Err(CatalogError::Incomplete(reason)),
        };
        if object.stream.is_some() || object.body.as_dictionary().is_none() {
            return Err(CatalogError::NotADictionary(object.origin));
        }
        let kind = match object.body.as_dictionary() {
            Some(dictionary) => catalog_type(self.field(dictionary, b"Type", budget)),
            None => CatalogType::Missing,
        };
        Ok(Catalog {
            reference,
            object,
            kind,
        })
    }
}

fn catalog_type(field: Field<'_>) -> CatalogType {
    match field {
        Field::Absent => CatalogType::Missing,
        Field::Duplicate(..) => CatalogType::Duplicate,
        Field::Incomplete(reason) => CatalogType::Incomplete(reason),
        Field::Present(_, Deref::Null(_)) => CatalogType::Missing,
        Field::Present(_, Deref::Incomplete(reason)) => CatalogType::Incomplete(reason),
        Field::Present(_, Deref::Value(value)) => match &value.value().kind {
            ValueKind::Name(name) if name == b"Catalog" => CatalogType::Catalog,
            ValueKind::Name(name) => CatalogType::OtherName(name.clone()),
            _ => CatalogType::NotAName(value.value().span),
        },
    }
}
