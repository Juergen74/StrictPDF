//! Resource dictionaries (ISO 32000-1 §7.8.3).
//!
//! Facts only: which categories a resource dictionary has, what each named
//! resource is, and where the structure departs from §7.8.3 or from the
//! discriminators of patterns (§8.7.3) and shadings (§8.7.4.5). Whether a
//! departure matters is decided above this crate.
//!
//! Lookups are layered so that every borrow has an owner: the caller keeps
//! the [`ValueRef`] of the resource dictionary, [`Document::resources`]
//! borrows it, [`Document::resource_category`] borrows that, and
//! [`Document::resource_entries`] borrows the category.

use std::collections::HashSet;

use strictpdf_core::{BudgetKind, IncompleteReason, Provenance, WorkBudget};
use strictpdf_parser::{Dictionary, DictionaryEntry, Value, ValueKind};

use crate::{Deref, Document, Field, NullCause, ObjectOrigin, ValueRef};

/// A resource category key of a resource dictionary (Table 33).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ResourceCategory {
    ExtGState,
    ColorSpace,
    Pattern,
    Shading,
    XObject,
    Font,
    ProcSet,
    Properties,
}

impl ResourceCategory {
    pub const ALL: [Self; 8] = [
        Self::ExtGState,
        Self::ColorSpace,
        Self::Pattern,
        Self::Shading,
        Self::XObject,
        Self::Font,
        Self::ProcSet,
        Self::Properties,
    ];

    pub fn key(self) -> &'static [u8] {
        match self {
            Self::ExtGState => b"ExtGState",
            Self::ColorSpace => b"ColorSpace",
            Self::Pattern => b"Pattern",
            Self::Shading => b"Shading",
            Self::XObject => b"XObject",
            Self::Font => b"Font",
            Self::ProcSet => b"ProcSet",
            Self::Properties => b"Properties",
        }
    }

    pub fn from_key(key: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// Whether a named resource of this category may be of `kind`. `null`
    /// is always allowed (§7.3.7: same as absent). `ProcSet` has no named
    /// resources.
    pub fn permits(self, kind: ObjectKind) -> bool {
        if kind == ObjectKind::Null {
            return true;
        }
        match self {
            Self::ExtGState | Self::Font | Self::Properties => kind == ObjectKind::Dictionary,
            Self::ColorSpace => matches!(kind, ObjectKind::Name | ObjectKind::Array),
            Self::Pattern | Self::Shading => {
                matches!(kind, ObjectKind::Dictionary | ObjectKind::Stream)
            }
            Self::XObject => kind == ObjectKind::Stream,
            Self::ProcSet => false,
        }
    }

    /// The discriminator key and its largest value, for categories whose
    /// subtype decides between a dictionary and a stream.
    fn discriminator(self) -> Option<(&'static [u8], i64)> {
        match self {
            Self::Pattern => Some((b"PatternType", 2)),
            Self::Shading => Some((b"ShadingType", 7)),
            _ => None,
        }
    }
}

/// The type of a value after references are followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ObjectKind {
    Null,
    Boolean,
    Integer,
    Real,
    String,
    Name,
    Array,
    Dictionary,
    Stream,
}

impl ObjectKind {
    /// The kind of a non-null value. `None` only for a reference, which a
    /// [`ValueRef`] never holds.
    pub fn of(value: &ValueRef<'_>) -> Option<Self> {
        if value.object().is_some_and(|o| o.stream.is_some()) {
            return Some(Self::Stream);
        }
        Some(match value.value().kind {
            ValueKind::Null => Self::Null,
            ValueKind::Boolean(_) => Self::Boolean,
            ValueKind::Integer(_) => Self::Integer,
            ValueKind::Real(_) => Self::Real,
            ValueKind::String(_) => Self::String,
            ValueKind::Name(_) => Self::Name,
            ValueKind::Array(_) => Self::Array,
            ValueKind::Dictionary(_) => Self::Dictionary,
            ValueKind::Reference(_) => return None,
        })
    }

    fn of_deref(value: &Deref<'_>) -> Option<Self> {
        match value {
            Deref::Value(value) => Self::of(value),
            Deref::Null(_) => Some(Self::Null),
            Deref::Incomplete(_) => None,
        }
    }
}

/// A resource dictionary and the object it was read from.
#[derive(Debug, Clone, PartialEq)]
pub struct Resources<'v> {
    pub dictionary: &'v Dictionary,
    pub origin: ObjectOrigin,
}

impl<'v> Resources<'v> {
    pub fn provenance_of(&self, span: strictpdf_core::ByteSpan) -> Provenance {
        self.origin.provenance_of(span)
    }

    /// Entries whose key is not a category of Table 33.
    pub fn unknown_keys(&self) -> impl Iterator<Item = &'v DictionaryEntry> + 'v {
        self.dictionary
            .iter()
            .filter(|e| ResourceCategory::from_key(&e.key).is_none())
    }
}

/// Why a value cannot be used as a resource dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourcesError {
    NotADictionary {
        found: Option<ObjectKind>,
        provenance: Provenance,
    },
}

/// A category entry with a non-null value.
#[derive(Debug, Clone, PartialEq)]
pub struct CategoryValue<'v> {
    pub category: ResourceCategory,
    pub entry: &'v DictionaryEntry,
    pub value: ValueRef<'v>,
    /// The object that holds the value: the category's own object when it
    /// is indirect, otherwise the resource dictionary's.
    pub origin: ObjectOrigin,
}

impl CategoryValue<'_> {
    pub fn provenance(&self) -> Provenance {
        self.origin.provenance_of(self.value.value().span)
    }
}

/// The outcome of looking up one category.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum CategoryLookup<'v> {
    Absent,
    /// Present with a value that counts as `null`: same as absent.
    Null(NullCause),
    /// The key appears more than once; no value is chosen.
    Duplicate,
    Present(CategoryValue<'v>),
    Incomplete(IncompleteReason),
}

/// The subtype of a pattern or shading resource, from `/PatternType` or
/// `/ShadingType`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Discriminator {
    /// A valid subtype number.
    Valid(u8),
    Absent,
    Duplicate,
    NotAnInteger,
    OutOfRange(i64),
    Incomplete(IncompleteReason),
}

/// A structural departure of a named resource from §7.8.3, §8.7.3 and
/// §8.7.4.5.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntryProblem {
    /// The value's type is not allowed for the category.
    WrongType(ObjectKind),
    /// The same name appears more than once in the category.
    DuplicateName,
    /// The pattern or shading discriminator is missing or invalid.
    Discriminator(Discriminator),
    /// The subtype needs a stream and the value is a dictionary, or the
    /// reverse (tiling patterns and shading types 4 to 7 are streams).
    StreamMismatch { subtype: u8, is_stream: bool },
}

/// A named resource in a category dictionary.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceEntry<'c> {
    pub category: ResourceCategory,
    pub entry: &'c DictionaryEntry,
    pub value: Deref<'c>,
    /// Provenance of the entry's value in the category dictionary.
    pub provenance: Provenance,
    /// Another entry of the category has the same name.
    pub duplicate: bool,
    /// For patterns and shadings with a dictionary or stream value.
    pub discriminator: Option<Discriminator>,
}

impl ResourceEntry<'_> {
    pub fn name(&self) -> &[u8] {
        &self.entry.key
    }

    /// The value's type; `None` when it could not be read.
    pub fn kind(&self) -> Option<ObjectKind> {
        ObjectKind::of_deref(&self.value)
    }

    /// The first structural problem, if any. An entry whose value could
    /// not be read has none: it is incomplete, see [`Self::kind`].
    pub fn problem(&self) -> Option<EntryProblem> {
        if self.duplicate {
            return Some(EntryProblem::DuplicateName);
        }
        let kind = self.kind()?;
        if !self.category.permits(kind) {
            return Some(EntryProblem::WrongType(kind));
        }
        match self.discriminator.clone()? {
            Discriminator::Valid(subtype) => {
                let is_stream = kind == ObjectKind::Stream;
                let wants_stream = match self.category {
                    ResourceCategory::Pattern => subtype == 1,
                    _ => subtype >= 4,
                };
                (is_stream != wants_stream)
                    .then_some(EntryProblem::StreamMismatch { subtype, is_stream })
            }
            Discriminator::Incomplete(_) => None,
            other => Some(EntryProblem::Discriminator(other)),
        }
    }
}

/// An element of a `/ProcSet` array (§14.2).
#[derive(Debug, Clone, PartialEq)]
pub struct ProcSetItem<'c> {
    pub value: Deref<'c>,
    pub provenance: Provenance,
    /// One of `PDF`, `Text`, `ImageB`, `ImageC`, `ImageI`.
    pub known: bool,
}

/// The contents of a category.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum CategoryEntries<'c> {
    /// Named resources, in file order.
    Named(Vec<ResourceEntry<'c>>),
    /// The `/ProcSet` array.
    ProcSet(Vec<ProcSetItem<'c>>),
    /// A dictionary category that is not a dictionary, or a `/ProcSet`
    /// that is not an array.
    WrongContainer {
        found: ObjectKind,
        provenance: Provenance,
    },
    Incomplete(IncompleteReason),
}

fn budget_error(e: strictpdf_core::Exhausted) -> IncompleteReason {
    IncompleteReason::BudgetExhausted { resource: e.kind }
}

impl Document<'_> {
    /// Reads `value` as a resource dictionary. `container` is the object
    /// that holds `value` when it is written directly (a page, a form
    /// XObject, a pattern).
    pub fn resources<'v>(
        &self,
        value: &'v ValueRef<'_>,
        container: ObjectOrigin,
    ) -> Result<Resources<'v>, ResourcesError> {
        let origin = value.object().map_or(container, |o| o.origin);
        let kind = ObjectKind::of(value);
        match value.value().as_dictionary() {
            Some(dictionary) if kind == Some(ObjectKind::Dictionary) => {
                Ok(Resources { dictionary, origin })
            }
            _ => Err(ResourcesError::NotADictionary {
                found: kind,
                provenance: origin.provenance_of(value.value().span),
            }),
        }
    }

    /// Looks up one category of a resource dictionary.
    pub fn resource_category<'v>(
        &self,
        resources: &Resources<'v>,
        category: ResourceCategory,
        budget: &mut WorkBudget,
    ) -> CategoryLookup<'v> {
        match self.field(resources.dictionary, category.key(), budget) {
            Field::Absent => CategoryLookup::Absent,
            Field::Duplicate(..) => CategoryLookup::Duplicate,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                CategoryLookup::Incomplete(reason)
            }
            Field::Present(_, Deref::Null(cause)) => CategoryLookup::Null(cause),
            Field::Present(entry, Deref::Value(value)) => {
                let origin = value.object().map_or(resources.origin, |o| o.origin);
                CategoryLookup::Present(CategoryValue {
                    category,
                    entry,
                    value,
                    origin,
                })
            }
        }
    }

    /// Reads the named resources of a category, or the `/ProcSet` array.
    /// Charges one work unit per entry, plus the cost of following
    /// references.
    pub fn resource_entries<'c>(
        &self,
        category: &'c CategoryValue<'_>,
        budget: &mut WorkBudget,
    ) -> CategoryEntries<'c> {
        let value: &'c Value = category.value.value();
        let found = ObjectKind::of(&category.value);
        let wrong = |found: Option<ObjectKind>| match found {
            Some(found) => CategoryEntries::WrongContainer {
                found,
                provenance: category.provenance(),
            },
            None => CategoryEntries::Incomplete(IncompleteReason::Unsupported {
                feature: "resource category held as a bare reference",
            }),
        };
        if category.category == ResourceCategory::ProcSet {
            let Some(items) = value
                .as_array()
                .filter(|_| found == Some(ObjectKind::Array))
            else {
                return wrong(found);
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                if let Err(e) = budget.charge(BudgetKind::Work, 1) {
                    return CategoryEntries::Incomplete(budget_error(e));
                }
                let value = self.deref(item, budget);
                if let Deref::Incomplete(reason) = value {
                    return CategoryEntries::Incomplete(reason);
                }
                let known = matches!(
                    value.value().and_then(Value::as_name),
                    Some(b"PDF" | b"Text" | b"ImageB" | b"ImageC" | b"ImageI")
                );
                out.push(ProcSetItem {
                    value,
                    provenance: category.origin.provenance_of(item.span),
                    known,
                });
            }
            return CategoryEntries::ProcSet(out);
        }
        let Some(dictionary) = value
            .as_dictionary()
            .filter(|_| found == Some(ObjectKind::Dictionary))
        else {
            return wrong(found);
        };
        let mut seen = HashSet::with_capacity(dictionary.len());
        let mut repeated = HashSet::new();
        for entry in dictionary.iter() {
            if !seen.insert(entry.key.as_slice()) {
                repeated.insert(entry.key.as_slice());
            }
        }
        let mut out = Vec::with_capacity(dictionary.len());
        for entry in dictionary.iter() {
            if let Err(e) = budget.charge(BudgetKind::Work, 1) {
                return CategoryEntries::Incomplete(budget_error(e));
            }
            let value = self.deref(&entry.value, budget);
            let discriminator = match (&value, category.category.discriminator()) {
                (Deref::Value(target), Some((key, max))) => target
                    .value()
                    .as_dictionary()
                    .map(|d| self.discriminator(d, key, max, budget)),
                _ => None,
            };
            out.push(ResourceEntry {
                category: category.category,
                entry,
                value,
                provenance: category.origin.provenance_of(entry.value.span),
                duplicate: repeated.contains(entry.key.as_slice()),
                discriminator,
            });
        }
        CategoryEntries::Named(out)
    }

    fn discriminator(
        &self,
        dictionary: &Dictionary,
        key: &[u8],
        max: i64,
        budget: &mut WorkBudget,
    ) -> Discriminator {
        match self.field(dictionary, key, budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => Discriminator::Absent,
            Field::Duplicate(..) => Discriminator::Duplicate,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                Discriminator::Incomplete(reason)
            }
            Field::Present(_, Deref::Value(value)) => match value.value().as_integer() {
                Some(n) if (1..=max).contains(&n) => {
                    u8::try_from(n).map_or(Discriminator::OutOfRange(n), Discriminator::Valid)
                }
                Some(n) => Discriminator::OutOfRange(n),
                None => Discriminator::NotAnInteger,
            },
        }
    }
}
