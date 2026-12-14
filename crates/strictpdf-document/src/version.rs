//! The PDF version in effect (ISO 32000-1 §7.5.2, §7.7.2) and developer
//! extensions (§7.12).

use strictpdf_core::{BudgetKind, IncompleteReason, Provenance, WorkBudget};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use crate::{Catalog, Deref, Document, Field, NullCause, ObjectOrigin};

/// A `major.minor` PDF version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PdfVersion {
    pub major: u8,
    pub minor: u8,
}

impl PdfVersion {
    pub const fn new(major: u8, minor: u8) -> Self {
        Self { major, minor }
    }

    /// Parses a version name such as `1.7` (decimal digits, one dot).
    pub fn parse_name(name: &[u8]) -> Option<Self> {
        let dot = name.iter().position(|b| *b == b'.')?;
        let (major, minor) = (name.get(..dot)?, name.get(dot + 1..)?);
        Some(Self {
            major: component(major)?,
            minor: component(minor)?,
        })
    }
}

fn component(digits: &[u8]) -> Option<u8> {
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The Catalog's `/Version` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CatalogVersion {
    Absent,
    Null(NullCause),
    Duplicate,
    /// A name that reads as a version.
    Declared {
        version: PdfVersion,
        provenance: Provenance,
    },
    /// A name that does not read as a version.
    Unrecognized {
        name: Vec<u8>,
        provenance: Provenance,
    },
    NotAName {
        provenance: Provenance,
    },
    Incomplete(IncompleteReason),
}

/// The header version and the Catalog's `/Version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveVersion {
    pub header: PdfVersion,
    pub catalog: CatalogVersion,
}

impl EffectiveVersion {
    /// The version in effect: the Catalog's when it is later than the
    /// header's, otherwise the header's (§7.7.2). `None` when `/Version`
    /// is present but unreadable, since it may name a later version.
    pub fn effective(&self) -> Option<PdfVersion> {
        match &self.catalog {
            CatalogVersion::Absent | CatalogVersion::Null(_) => Some(self.header),
            CatalogVersion::Declared { version, .. } => Some(self.header.max(*version)),
            _ => None,
        }
    }

    /// `/Version` names a version earlier than the header's. Allowed, but
    /// then it has no effect.
    pub fn catalog_is_older(&self) -> bool {
        matches!(&self.catalog, CatalogVersion::Declared { version, .. } if *version < self.header)
    }
}

/// A field of a developer extensions dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtensionField<T> {
    Absent,
    Null,
    Duplicate,
    Value(T),
    /// Present with a value of the wrong type or form.
    Malformed(Provenance),
    Incomplete(IncompleteReason),
}

/// One developer extensions dictionary (Table 49).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeveloperExtension {
    /// The developer prefix: the key in `/Extensions`.
    pub prefix: Vec<u8>,
    pub provenance: Provenance,
    /// `/Type`; when present it must be `DeveloperExtensions`.
    pub kind: ExtensionField<Vec<u8>>,
    pub base_version: ExtensionField<PdfVersion>,
    pub level: ExtensionField<i64>,
    /// Keys other than `Type`, `BaseVersion` and `ExtensionLevel`.
    pub other_keys: Vec<Vec<u8>>,
}

/// A problem in the `/Extensions` structure itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtensionsProblem {
    /// `/Extensions` is not a dictionary.
    NotADictionary { provenance: Provenance },
    /// `/Extensions` has `/Type` other than the name `Extensions`.
    WrongType { provenance: Provenance },
    /// A prefix appears more than once.
    DuplicatePrefix { prefix: Vec<u8> },
    /// A prefix's value is not a dictionary (or, in PDF 2.0, an array of
    /// dictionaries).
    NotAnExtension {
        prefix: Vec<u8>,
        provenance: Provenance,
    },
}

/// The Catalog's `/Extensions` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Extensions {
    Absent,
    Null(NullCause),
    Duplicate,
    /// Declarations in file order, and structural problems.
    Present {
        declarations: Vec<DeveloperExtension>,
        problems: Vec<ExtensionsProblem>,
    },
    Incomplete(IncompleteReason),
}

impl Document<'_> {
    /// The header version and the Catalog's `/Version`.
    pub fn version(&self, catalog: &Catalog, budget: &mut WorkBudget) -> EffectiveVersion {
        let header = self.header();
        let origin = catalog.object.origin;
        let catalog = match self.field(catalog.dictionary(), b"Version", budget) {
            Field::Absent => CatalogVersion::Absent,
            Field::Duplicate(..) => CatalogVersion::Duplicate,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                CatalogVersion::Incomplete(reason)
            }
            Field::Present(_, Deref::Null(cause)) => CatalogVersion::Null(cause),
            Field::Present(_, Deref::Value(value)) => {
                let origin = value.object().map_or(origin, |o| o.origin);
                let provenance = origin.provenance_of(value.value().span);
                match value.value().as_name() {
                    Some(name) => match PdfVersion::parse_name(name) {
                        Some(version) => CatalogVersion::Declared {
                            version,
                            provenance,
                        },
                        None => CatalogVersion::Unrecognized {
                            name: name.to_vec(),
                            provenance,
                        },
                    },
                    None => CatalogVersion::NotAName { provenance },
                }
            }
        };
        EffectiveVersion {
            header: PdfVersion::new(header.major, header.minor),
            catalog,
        }
    }

    /// The Catalog's developer extensions.
    pub fn extensions(&self, catalog: &Catalog, budget: &mut WorkBudget) -> Extensions {
        let origin = catalog.object.origin;
        let value = match self.field(catalog.dictionary(), b"Extensions", budget) {
            Field::Absent => return Extensions::Absent,
            Field::Duplicate(..) => return Extensions::Duplicate,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return Extensions::Incomplete(reason);
            }
            Field::Present(_, Deref::Null(cause)) => return Extensions::Null(cause),
            Field::Present(_, Deref::Value(value)) => value,
        };
        let origin = value.object().map_or(origin, |o| o.origin);
        let mut declarations = Vec::new();
        let mut problems = Vec::new();
        let is_stream = value.object().is_some_and(|o| o.stream.is_some());
        let Some(dictionary) = value.value().as_dictionary().filter(|_| !is_stream) else {
            problems.push(ExtensionsProblem::NotADictionary {
                provenance: origin.provenance_of(value.value().span),
            });
            return Extensions::Present {
                declarations,
                problems,
            };
        };
        let mut prefixes: Vec<&[u8]> = Vec::with_capacity(dictionary.len());
        for entry in dictionary.iter() {
            if let Err(e) = budget.charge(BudgetKind::Work, 1) {
                return Extensions::Incomplete(IncompleteReason::BudgetExhausted {
                    resource: e.kind,
                });
            }
            if entry.key == b"Type" {
                match self.deref(&entry.value, budget) {
                    Deref::Value(v) if v.value().as_name() == Some(b"Extensions") => {}
                    Deref::Null(_) => {}
                    Deref::Incomplete(reason) => return Extensions::Incomplete(reason),
                    Deref::Value(_) => problems.push(ExtensionsProblem::WrongType {
                        provenance: origin.provenance_of(entry.value.span),
                    }),
                }
                continue;
            }
            if prefixes.contains(&entry.key.as_slice()) {
                problems.push(ExtensionsProblem::DuplicatePrefix {
                    prefix: entry.key.clone(),
                });
                continue;
            }
            prefixes.push(&entry.key);
            let target = match self.deref(&entry.value, budget) {
                Deref::Null(_) => continue,
                Deref::Incomplete(reason) => return Extensions::Incomplete(reason),
                Deref::Value(target) => target,
            };
            let target_origin = target.object().map_or(origin, |o| o.origin);
            let not_an_extension = || ExtensionsProblem::NotAnExtension {
                prefix: entry.key.clone(),
                provenance: origin.provenance_of(entry.value.span),
            };
            if target.object().is_some_and(|o| o.stream.is_some()) {
                problems.push(not_an_extension());
                continue;
            }
            match &target.value().kind {
                ValueKind::Dictionary(d) => {
                    match self.developer_extension(
                        &entry.key,
                        d,
                        target.value(),
                        target_origin,
                        budget,
                    ) {
                        Ok(declaration) => declarations.push(declaration),
                        Err(reason) => return Extensions::Incomplete(reason),
                    }
                }
                // PDF 2.0 (ISO 32000-2 §7.12.3) allows an array of them.
                ValueKind::Array(items) => {
                    for item in items {
                        match self.deref(item, budget) {
                            Deref::Null(_) => {}
                            Deref::Incomplete(reason) => return Extensions::Incomplete(reason),
                            Deref::Value(element) => {
                                let element_origin =
                                    element.object().map_or(target_origin, |o| o.origin);
                                match element
                                    .value()
                                    .as_dictionary()
                                    .filter(|_| element.object().is_none_or(|o| o.stream.is_none()))
                                {
                                    Some(d) => match self.developer_extension(
                                        &entry.key,
                                        d,
                                        element.value(),
                                        element_origin,
                                        budget,
                                    ) {
                                        Ok(declaration) => declarations.push(declaration),
                                        Err(reason) => return Extensions::Incomplete(reason),
                                    },
                                    None => problems.push(not_an_extension()),
                                }
                            }
                        }
                    }
                }
                _ => problems.push(not_an_extension()),
            }
        }
        Extensions::Present {
            declarations,
            problems,
        }
    }

    fn developer_extension(
        &self,
        prefix: &[u8],
        dictionary: &Dictionary,
        value: &Value,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<DeveloperExtension, IncompleteReason> {
        let kind = self.extension_field(dictionary, b"Type", origin, budget, |v| {
            v.as_name().map(<[u8]>::to_vec)
        });
        let base_version = self.extension_field(dictionary, b"BaseVersion", origin, budget, |v| {
            v.as_name().and_then(PdfVersion::parse_name)
        });
        let level =
            self.extension_field(dictionary, b"ExtensionLevel", origin, budget, |v| {
                match v.kind {
                    ValueKind::Integer(_) => v.as_integer(),
                    _ => None,
                }
            });
        if let Some(reason) = incomplete(&kind)
            .or_else(|| incomplete(&base_version))
            .or_else(|| incomplete(&level))
        {
            return Err(reason);
        }
        let other_keys = dictionary
            .iter()
            .filter(|e| {
                !matches!(
                    e.key.as_slice(),
                    b"Type" | b"BaseVersion" | b"ExtensionLevel"
                )
            })
            .map(|e| e.key.clone())
            .collect();
        Ok(DeveloperExtension {
            prefix: prefix.to_vec(),
            provenance: origin.provenance_of(value.span),
            kind,
            base_version,
            level,
            other_keys,
        })
    }

    fn extension_field<T>(
        &self,
        dictionary: &Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
        read: impl FnOnce(&Value) -> Option<T>,
    ) -> ExtensionField<T> {
        match self.field(dictionary, key, budget) {
            Field::Absent => ExtensionField::Absent,
            Field::Duplicate(..) => ExtensionField::Duplicate,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                ExtensionField::Incomplete(reason)
            }
            Field::Present(_, Deref::Null(_)) => ExtensionField::Null,
            Field::Present(_, Deref::Value(value)) => match read(value.value()) {
                Some(v) => ExtensionField::Value(v),
                None => ExtensionField::Malformed(
                    value
                        .object()
                        .map_or(origin, |o| o.origin)
                        .provenance_of(value.value().span),
                ),
            },
        }
    }
}

fn incomplete<T>(field: &ExtensionField<T>) -> Option<IncompleteReason> {
    match field {
        ExtensionField::Incomplete(reason) => Some(reason.clone()),
        _ => None,
    }
}
