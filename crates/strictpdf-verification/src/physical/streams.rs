//! Stream objects (ISO 32000-1 §7.3.8): how each one is delimited, and
//! what its dictionary declares about external data and filters.
//!
//! Every stream written in the file is covered, in every revision and
//! whether or not anything refers to it: cross-reference streams and object
//! streams included. Indirect values in a stream dictionary are read in the
//! cross-reference view of the revision whose bytes hold the stream.

use std::collections::BTreeMap;

use strictpdf_core::{
    ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance, RevisionId, WorkBudget,
};
use strictpdf_document::{Deref, Document, FilterChain};
use strictpdf_parser::{Lookup, PhysicalObject, Value, ValueKind};

use super::Eol;
use crate::{Facts, Observation};

/// How a stream's data is delimited in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFramingFact {
    pub object: ObjRef,
    pub revision: RevisionId,
    /// The EOL after the `stream` keyword (the parser accepts LF and CR LF
    /// only).
    pub keyword_eol: Eol,
    /// The `/Length` value.
    pub declared_length: u64,
    /// The data as `/Length` delimits it.
    pub data: ByteSpan,
    /// The `endstream` keyword.
    pub endstream: ByteSpan,
    /// The EOL marker between the data and `endstream`, outside the bytes
    /// `/Length` counts (the parser accepts at most one).
    pub eol_after_data: Option<Eol>,
    /// The EOL marker that ends right where `endstream` starts, whether it
    /// is the one after the data or the data's own last byte(s).
    pub eol_before_endstream: Option<Eol>,
}

impl StreamFramingFact {
    /// The number of bytes from the start of the data to `endstream`,
    /// less the EOL marker between them that `/Length` does not count.
    ///
    /// A final EOL that `/Length` does count is data, as veraPDF and 0.8
    /// read ISO 19005-3 §6.1.7.1: such a stream lacks the EOL before
    /// `endstream` (`eol_after_data` is `None`) rather than having a wrong
    /// length. The parser only accepts streams whose `endstream` follows
    /// the declared length, so today the two lengths always agree.
    pub fn measured_length(&self) -> u64 {
        let end = self
            .endstream
            .start
            .saturating_sub(self.eol_after_data.map_or(0, Eol::len));
        u64::try_from(end.saturating_sub(self.data.start)).unwrap_or(u64::MAX)
    }
}

/// The value of a stream dictionary key that points to external data
/// (`/F`, `/FFilter`, `/FDecodeParms`, and the spelling `/FDecodeParams`
/// printed in ISO 19005-3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalKey {
    /// The key, without `/`.
    pub key: Vec<u8>,
    /// Span of the key.
    pub span: ByteSpan,
    /// `null`, or a reference to nothing (§7.3.10): the key has no value.
    pub null: bool,
}

/// The `/Name` of a `Crypt` filter's decode parameters (§7.4.10).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CryptFilterName {
    /// No parameters, or no `/Name`: the default, `Identity`.
    Default,
    Named(Vec<u8>),
    /// `/Name` is not a name.
    NotAName,
}

/// One stage of a declared filter chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterStage {
    /// The filter name, without `/`.
    pub name: Vec<u8>,
    /// Span of the name in the file.
    pub span: ByteSpan,
    /// Position in the chain, 0 first.
    pub index: usize,
    /// For `Crypt` stages: the crypt filter's name.
    pub crypt: Option<CryptFilterName>,
}

/// The filters a stream declares.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclaredFilters {
    /// In decoding order; empty for unfiltered data.
    Stages(Vec<FilterStage>),
    /// `/Filter` or `/DecodeParms` contradicts ISO 32000-1 Table 5.
    Malformed { detail: &'static str },
}

/// What a stream dictionary declares about where the data is and how it is
/// encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamDeclarationFact {
    pub object: ObjRef,
    pub revision: RevisionId,
    /// External-data keys present in the dictionary, in key order.
    pub external: Vec<ExternalKey>,
    pub filters: DeclaredFilters,
}

/// Both stream fact families, collected in one pass over the streams.
pub(crate) struct StreamFacts {
    pub framing: Facts<StreamFramingFact>,
    pub declarations: Facts<StreamDeclarationFact>,
}

const EXTERNAL_KEYS: [&[u8]; 4] = [b"F", b"FFilter", b"FDecodeParms", b"FDecodeParams"];

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> StreamFacts {
    let input = document.input();
    let mut framing = Vec::new();
    let mut declarations = Vec::new();
    let mut completeness = Completeness::Complete;
    let mut views: BTreeMap<usize, Document<'_>> = BTreeMap::new();
    for object in document
        .inventory()
        .objects
        .iter()
        .filter(|o| o.stream_data.is_some())
    {
        if let std::collections::btree_map::Entry::Vacant(slot) = views.entry(object.revision) {
            let Ok(view) = document.at_revision(revision_id(object.revision)) else {
                completeness =
                    incomplete(completeness, unsupported("revision could not be opened"));
                continue;
            };
            slot.insert(view);
        }
        let Some(view) = views.get(&object.revision) else {
            continue;
        };
        match one(input, view, object, budget) {
            Ok((frame, declaration)) => {
                framing.push(frame);
                declarations.push(declaration);
            }
            Err(Stop::Skip(reason)) => completeness = incomplete(completeness, reason),
            Err(Stop::Budget(reason)) => {
                completeness = incomplete(completeness, reason);
                break;
            }
        }
    }
    StreamFacts {
        framing: Facts {
            observations: framing,
            completeness: completeness.clone(),
        },
        declarations: Facts {
            observations: declarations,
            completeness,
        },
    }
}

enum Stop {
    /// This stream could not be read; others may.
    Skip(IncompleteReason),
    /// The budget is gone.
    Budget(IncompleteReason),
}

fn stop(reason: IncompleteReason) -> Stop {
    match reason {
        IncompleteReason::BudgetExhausted { .. } => Stop::Budget(reason),
        other => Stop::Skip(other),
    }
}

fn unsupported(feature: &'static str) -> IncompleteReason {
    IncompleteReason::Unsupported { feature }
}

/// Keeps the first reason.
fn incomplete(current: Completeness, reason: IncompleteReason) -> Completeness {
    match current {
        Completeness::Complete => Completeness::Incomplete(reason),
        other => other,
    }
}

fn revision_id(index: usize) -> RevisionId {
    RevisionId(u32::try_from(index).unwrap_or(u32::MAX))
}

#[allow(clippy::type_complexity)]
fn one(
    input: &[u8],
    view: &Document<'_>,
    object: &PhysicalObject,
    budget: &mut WorkBudget,
) -> Result<
    (
        Observation<StreamFramingFact>,
        Observation<StreamDeclarationFact>,
    ),
    Stop,
> {
    let resolved = view.read_physical(object, budget).map_err(stop)?;
    let Some(stream) = resolved.stream.as_ref() else {
        return Err(Stop::Skip(unsupported(
            "inventoried stream read back without data",
        )));
    };
    let Some(dictionary) = resolved.body.as_dictionary() else {
        return Err(Stop::Skip(unsupported("stream without a dictionary")));
    };
    let revision = revision_id(object.revision);
    let at = |span| {
        Provenance::at(span)
            .with_object(object.id)
            .with_revision(revision)
    };
    let keyword_eol = super::eol_at(input, stream.keyword.end).unwrap_or(Eol::Lf);
    let frame = StreamFramingFact {
        object: object.id,
        revision,
        keyword_eol,
        declared_length: stream.length,
        data: stream.data,
        endstream: stream.endstream,
        eol_after_data: super::eol_at(input, stream.data.end)
            .filter(|eol| stream.data.end + eol.len() == stream.endstream.start),
        eol_before_endstream: eol_ending_at(input, stream.endstream.start),
    };
    let mut external = Vec::new();
    for entry in dictionary
        .iter()
        .filter(|e| EXTERNAL_KEYS.contains(&e.key.as_slice()))
    {
        let null = match view.deref(&entry.value, budget) {
            Deref::Null(_) => true,
            Deref::Value(_) => false,
            Deref::Incomplete(reason) => return Err(stop(reason)),
            _ => return Err(Stop::Skip(unsupported("unknown dereference outcome"))),
        };
        external.push(ExternalKey {
            key: entry.key.clone(),
            span: entry.key_span,
            null,
        });
    }
    let Some(access) = view.stream(&resolved, budget) else {
        return Err(Stop::Skip(unsupported("stream access unavailable")));
    };
    let filters = match access.filters {
        FilterChain::Declared(stages) => DeclaredFilters::Stages(
            stages
                .into_iter()
                .enumerate()
                .map(|(index, stage)| FilterStage {
                    crypt: (stage.name == b"Crypt").then(|| crypt_name(stage.params.as_ref())),
                    name: stage.name,
                    span: stage.span,
                    index,
                })
                .collect(),
        ),
        FilterChain::Malformed { detail, .. } => DeclaredFilters::Malformed { detail },
        FilterChain::Incomplete(reason) => return Err(stop(reason)),
        _ => return Err(Stop::Skip(unsupported("unknown filter chain outcome"))),
    };
    let frame_span = if frame.measured_length() == frame.declared_length {
        stream.endstream
    } else {
        stream.data
    };
    Ok((
        Observation {
            fact: frame,
            provenance: at(frame_span),
        },
        Observation {
            fact: StreamDeclarationFact {
                object: object.id,
                revision,
                external,
                filters,
            },
            provenance: at(stream.dictionary),
        },
    ))
}

/// The EOL marker whose last byte is just before `offset`.
fn eol_ending_at(input: &[u8], offset: usize) -> Option<Eol> {
    let before = input.get(..offset)?;
    match before {
        [.., b'\r', b'\n'] => Some(Eol::CrLf),
        [.., b'\n'] => Some(Eol::Lf),
        [.., b'\r'] => Some(Eol::Cr),
        _ => None,
    }
}

/// The `/Name` of `Crypt` parameters, read directly (the parameters
/// dictionary itself was already read through references).
fn crypt_name(params: Option<&Value>) -> CryptFilterName {
    let Some(dictionary) = params.and_then(Value::as_dictionary) else {
        return CryptFilterName::Default;
    };
    match dictionary.get(b"Name") {
        Lookup::Missing => CryptFilterName::Default,
        Lookup::Unique(entry) => match &entry.value.kind {
            ValueKind::Null => CryptFilterName::Default,
            ValueKind::Name(name) => CryptFilterName::Named(name.clone()),
            _ => CryptFilterName::NotAName,
        },
        Lookup::Duplicate(..) => CryptFilterName::NotAName,
    }
}
