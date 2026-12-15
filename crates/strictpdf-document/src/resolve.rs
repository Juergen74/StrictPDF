//! Object resolution in the selected revision (ISO 32000-1 §7.3.10, §7.5.7).
//!
//! Every outcome is explicit: an object, a free entry, a missing entry, a
//! generation mismatch, or "could not be established" with a reason. There
//! is no search, repair or fallback to another revision. Objects are read
//! again from their inventoried location, so a resolved object always
//! matches the bytes the physical walk accounted for.

use std::sync::Arc;

use strictpdf_core::{
    BudgetKind, ByteSpan, DecodedSpan, Exhausted, IncompleteReason, ObjRef, Provenance,
    RetainedCharge, RevisionId, WorkBudget,
};
use strictpdf_parser::{
    EntryKind, ObjectStream, PhysicalObject, Stream, SyntaxError, Value, parse_object_stream,
};

use crate::Document;
use crate::document::revision_id;

/// Where an object's bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Location {
    /// An indirect object in the file. Value spans are file offsets.
    File {
        span: ByteSpan,
        /// The revision whose bytes contain the object.
        revision: RevisionId,
    },
    /// A member of an object stream. Value spans are offsets in the
    /// container's decoded data, never file offsets.
    Compressed {
        container: ObjRef,
        /// The container object in the file.
        container_span: ByteSpan,
        container_revision: RevisionId,
        /// The member's index in the container.
        index: u64,
        /// The member in the container's decoded data.
        decoded: ByteSpan,
    },
}

/// How an object was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectOrigin {
    pub id: ObjRef,
    /// The revision the document shows.
    pub selected: RevisionId,
    /// The revision whose cross-reference entry was used.
    pub entry_revision: RevisionId,
    pub location: Location,
}

impl ObjectOrigin {
    /// Provenance of the object as a whole.
    pub fn provenance(&self) -> Provenance {
        match self.location {
            Location::File { span, revision } => Provenance::at(span)
                .with_object(self.id)
                .with_revision(revision),
            Location::Compressed {
                container,
                container_span,
                container_revision,
                decoded,
                ..
            } => Provenance::at(container_span)
                .with_object(self.id)
                .with_revision(container_revision)
                .with_decoded(DecodedSpan {
                    stream: container,
                    span: decoded,
                }),
        }
    }

    /// Provenance of a span read from this object's value: a file span for
    /// direct objects, a decoded span inside the container for compressed
    /// ones (the file span is then the whole container).
    pub fn provenance_of(&self, span: ByteSpan) -> Provenance {
        match self.location {
            Location::File { .. } => Provenance {
                span: Some(span),
                ..self.provenance()
            },
            Location::Compressed { container, .. } => self.provenance().with_decoded(DecodedSpan {
                stream: container,
                span,
            }),
        }
    }
}

/// A resolved indirect object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedObject {
    pub origin: ObjectOrigin,
    /// The object's value. Spans are in the coordinates of
    /// [`ObjectOrigin::location`].
    pub body: Value,
    /// Stream data boundaries, for stream objects (never compressed).
    pub stream: Option<Stream>,
}

/// The outcome of resolving a reference.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution {
    Object(Arc<ResolvedObject>),
    /// The effective entry is free.
    Free {
        entry_revision: RevisionId,
    },
    /// No revision up to the selected one has an entry for the number.
    Missing,
    /// The number is defined with another generation (`found`). Compressed
    /// objects always have generation 0.
    GenerationMismatch {
        found: u16,
        entry_revision: RevisionId,
    },
    /// Could not be established: budget, unsupported feature, or bytes the
    /// inventory accepted that no longer parse with the given limits.
    Incomplete(IncompleteReason),
}

impl Resolution {
    pub fn object(&self) -> Option<&Arc<ResolvedObject>> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }
}

/// A decoded object stream kept for later members.
#[derive(Debug)]
pub(crate) struct Container {
    stream: ObjectStream,
    object: PhysicalObject,
    _charge: RetainedCharge,
}

fn exhausted(e: Exhausted) -> IncompleteReason {
    IncompleteReason::BudgetExhausted { resource: e.kind }
}

fn from_syntax(error: &SyntaxError, object: ObjRef) -> IncompleteReason {
    if error.is_inconclusive() {
        IncompleteReason::Unsupported {
            feature: error.detail,
        }
    } else {
        let mut at = Provenance {
            span: ByteSpan::new(error.offset, error.offset),
            object: Some(object),
            ..Provenance::default()
        };
        at.decoded = error.decoded;
        IncompleteReason::Malformed {
            at,
            detail: error.detail,
        }
    }
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

impl Document<'_> {
    /// Resolves `reference` in the selected revision.
    ///
    /// Charges one work unit plus the size of every object parsed, and the
    /// decoded size of an object stream the first time one is opened.
    pub fn resolve(&self, reference: ObjRef, budget: &mut WorkBudget) -> Resolution {
        match self.resolve_inner(reference, budget) {
            Ok(resolution) => resolution,
            Err(reason) => Resolution::Incomplete(reason),
        }
    }

    fn resolve_inner(
        &self,
        reference: ObjRef,
        budget: &mut WorkBudget,
    ) -> Result<Resolution, IncompleteReason> {
        budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
        let Some(effective) = self.entry(reference.num) else {
            return Ok(Resolution::Missing);
        };
        let entry_revision = effective.revision;
        let entry_index = effective.revision.0 as usize;
        let origin = |location| ObjectOrigin {
            id: reference,
            selected: self.revision(),
            entry_revision,
            location,
        };
        match effective.entry.kind {
            EntryKind::Free { .. } => Ok(Resolution::Free { entry_revision }),
            EntryKind::InUse { offset } => {
                if effective.entry.generation != reference.generation {
                    return Ok(Resolution::GenerationMismatch {
                        found: effective.entry.generation,
                        entry_revision,
                    });
                }
                let physical = self.physical(offset, reference)?;
                let parsed = self.parse(&physical, budget)?;
                Ok(Resolution::Object(Arc::new(ResolvedObject {
                    origin: origin(Location::File {
                        span: physical.span,
                        revision: revision_id(physical.revision),
                    }),
                    body: parsed.body,
                    stream: parsed.stream,
                })))
            }
            EntryKind::Compressed { stream, index } => {
                if reference.generation != 0 {
                    return Ok(Resolution::GenerationMismatch {
                        found: 0,
                        entry_revision,
                    });
                }
                let member = self
                    .members
                    .get(&(entry_index, reference.num))
                    .and_then(|i| self.inventory.compressed.get(*i))
                    .filter(|m| m.container.num == stream && m.index == index)
                    .ok_or(IncompleteReason::Unresolvable { reference })?;
                let container = self.container(entry_index, member.container, budget)?;
                let member_index = usize::try_from(index)
                    .map_err(|_| IncompleteReason::Unresolvable { reference })?;
                budget
                    .charge(BudgetKind::Work, len_u64(member.member.span.len()))
                    .map_err(exhausted)?;
                let body = container
                    .stream
                    .value(member_index, self.limits.object)
                    .map_err(|e| {
                        from_syntax(
                            &e.in_decoded_of(member.container, container.object.span.start),
                            reference,
                        )
                    })?;
                Ok(Resolution::Object(Arc::new(ResolvedObject {
                    origin: origin(Location::Compressed {
                        container: member.container,
                        container_span: container.object.span,
                        container_revision: revision_id(container.object.revision),
                        index,
                        decoded: member.member.span,
                    }),
                    body,
                    stream: None,
                })))
            }
        }
    }

    /// Reads an object located by the physical inventory as it is written,
    /// without going through any cross-reference entry: for facts about
    /// every object in the file, superseded ones included. `entry_revision`
    /// in the origin is the revision whose bytes hold the object.
    ///
    /// Charges the same work as [`Document::resolve`].
    pub fn read_physical(
        &self,
        object: &PhysicalObject,
        budget: &mut WorkBudget,
    ) -> Result<Arc<ResolvedObject>, IncompleteReason> {
        budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
        let parsed = self.parse(object, budget)?;
        Ok(Arc::new(ResolvedObject {
            origin: ObjectOrigin {
                id: object.id,
                selected: self.revision(),
                entry_revision: revision_id(object.revision),
                location: Location::File {
                    span: object.span,
                    revision: revision_id(object.revision),
                },
            },
            body: parsed.body,
            stream: parsed.stream,
        }))
    }

    /// The inventoried object at `offset`, which must be `expected`.
    fn physical(
        &self,
        offset: usize,
        expected: ObjRef,
    ) -> Result<PhysicalObject, IncompleteReason> {
        self.inventory
            .object_at(offset)
            .filter(|object| object.id == expected)
            .copied()
            .ok_or(IncompleteReason::Unresolvable {
                reference: expected,
            })
    }

    fn parse(
        &self,
        object: &PhysicalObject,
        budget: &mut WorkBudget,
    ) -> Result<strictpdf_parser::IndirectObject, IncompleteReason> {
        let size = object
            .stream_data
            .map_or(object.span.len(), |data| object.span.len() - data.len());
        budget
            .charge(BudgetKind::Work, len_u64(size))
            .map_err(exhausted)?;
        self.inventory
            .parse_object(self.input, object, self.limits)
            .map_err(|e| from_syntax(&e, object.id))
    }

    /// The decoded object stream `container`, as the cross-reference view
    /// of revision `entry_revision` locates it. Decoded once and kept.
    fn container(
        &self,
        entry_revision: usize,
        container: ObjRef,
        budget: &mut WorkBudget,
    ) -> Result<Arc<Container>, IncompleteReason> {
        let unresolvable = IncompleteReason::Unresolvable {
            reference: container,
        };
        let offset = match self.inventory.entry_as_of(entry_revision, container.num) {
            Some((_, entry)) => match entry.kind {
                EntryKind::InUse { offset } if entry.generation == container.generation => offset,
                _ => return Err(unresolvable),
            },
            None => return Err(unresolvable),
        };
        if let Some(found) = self.cached(offset) {
            return Ok(found);
        }
        let physical = self.physical(offset, container)?;
        let data = physical.stream_data.map_or(0, |data| data.len());
        budget
            .charge(BudgetKind::Work, len_u64(physical.span.len() - data))
            .map_err(exhausted)?;
        let object = self
            .inventory
            .parse_object(self.input, &physical, self.limits)
            .map_err(|e| from_syntax(&e, container))?;
        let mut limits = self.limits;
        let remaining = budget.remaining(BudgetKind::DecodedBytes);
        limits.stream_bytes = limits
            .stream_bytes
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        // Charges the decode it does.
        let stream = parse_object_stream(self.input, &object, limits, budget).map_err(|e| {
            if e.kind == strictpdf_parser::SyntaxErrorKind::BudgetExhausted {
                IncompleteReason::BudgetExhausted {
                    resource: BudgetKind::Work,
                }
            } else if e.kind == strictpdf_parser::SyntaxErrorKind::ResourceLimit
                && limits.stream_bytes < self.limits.stream_bytes
            {
                IncompleteReason::BudgetExhausted {
                    resource: BudgetKind::DecodedBytes,
                }
            } else {
                from_syntax(&e, container)
            }
        })?;
        if stream.filtered {
            budget
                .charge(BudgetKind::DecodedBytes, len_u64(stream.data.len()))
                .map_err(exhausted)?;
        }
        let charge = budget.retain(stream.data.len()).map_err(exhausted)?;
        let entry = Arc::new(Container {
            stream,
            object: physical,
            _charge: charge,
        });
        if let Ok(mut cache) = self.containers.lock() {
            cache.insert(offset, Arc::clone(&entry));
        }
        Ok(entry)
    }

    fn cached(&self, offset: usize) -> Option<Arc<Container>> {
        self.containers
            .lock()
            .ok()
            .and_then(|cache| cache.get(&offset).cloned())
    }
}

trait InDecoded {
    fn in_decoded_of(self, stream: ObjRef, object_offset: usize) -> Self;
}

impl InDecoded for SyntaxError {
    /// Member parse errors are in decoded coordinates; label them so.
    fn in_decoded_of(mut self, stream: ObjRef, object_offset: usize) -> Self {
        if self.decoded.is_none() {
            self.decoded = Some(DecodedSpan {
                stream,
                span: ByteSpan {
                    start: self.offset,
                    end: self.offset,
                },
            });
            self.offset = object_offset;
        }
        self
    }
}
