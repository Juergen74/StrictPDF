//! Scanning one content stream: decode, tokenize, and keep the state the
//! facts need (graphics-state nesting, compatibility sections, inline
//! images). Nothing is drawn and no operand is checked against its
//! operator; later families add that state here as they need it.

use std::borrow::Cow;

use strictpdf_core::{
    BudgetKind, ByteSpan, DecodedSpan, IncompleteReason, ObjRef, Provenance, RetainedCharge,
    WorkBudget,
};
use strictpdf_document::{CategoryLookup, Decoded, Deref, Document, Field, ResourceCategory};
use strictpdf_parser::SyntaxError;
use strictpdf_parser::content::{
    ContentItem, ContentLimits, ContentParser, InlineDataError, inline_data_length,
};

use super::colour::{ColourOut, Profiles, Tracker};
use super::discovery::Unit;
use super::graphics::{IntentSource, RenderingIntentFact};
use super::paint::{Gathered, PaintTracker, StreamOverprint, StreamResources, StreamTransparency};
use super::text::{TextShowFact, TextTracker};
use super::{
    AssociatedFileMarkFact, ContentContext, ContentStreamFact, InlineImageFact, MarkProperty,
    UndefinedOperatorFact, inline, operators,
};
use crate::Observation;
use crate::syntax::Census;

/// Inline image data larger than this (decoded) is not followed.
const INLINE_INFLATE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct Output {
    pub streams: Vec<Observation<ContentStreamFact>>,
    pub undefined: Vec<Observation<UndefinedOperatorFact>>,
    /// `DP`/`MP` points tagged `/AF`.
    pub af_marks: Vec<Observation<AssociatedFileMarkFact>>,
    /// The first reason an `/AF` point's property could not be read.
    pub af_gap: Option<IncompleteReason>,
    pub inline_images: Vec<Observation<InlineImageFact>>,
    /// Notable operand values (Annex C limits, odd hexadecimal strings).
    pub syntax: Census,
    /// Colour space uses and spot colour spaces.
    pub colour: ColourOut,
    /// Rendering intents named by `ri` and inline images.
    pub intents: Vec<Observation<RenderingIntentFact>>,
    pub profiles: Profiles,
    /// The first reason a colour use could not be established.
    pub colour_gap: Option<IncompleteReason>,
    pub text_shows: Vec<Observation<TextShowFact>>,
    /// The first reason a text font could not be established.
    pub text_gap: Option<IncompleteReason>,
    pub transparency: Gathered<StreamTransparency>,
    pub overprint: Gathered<StreamOverprint>,
    pub resources: Gathered<StreamResources>,
    /// The first reason a painting state could not be established.
    pub paint_gap: Option<IncompleteReason>,
}

/// Records a gap in one family's evidence; budget exhaustion stops the
/// scan.
fn gap(
    slot: &mut Option<IncompleteReason>,
    result: Result<(), IncompleteReason>,
) -> Result<(), IncompleteReason> {
    match result {
        Err(reason @ IncompleteReason::BudgetExhausted { .. }) => Err(reason),
        Err(reason) => {
            slot.get_or_insert(reason);
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

impl Output {
    fn colour_gap(&mut self, result: Result<(), IncompleteReason>) -> Result<(), IncompleteReason> {
        gap(&mut self.colour_gap, result)
    }
}

/// A stream's place in the scanned bytes.
struct Segment {
    start: usize,
    stream: ObjRef,
    data: ByteSpan,
}

/// The decoded bytes of a unit: one stream, or a page's streams joined
/// with a line feed between them (§7.8.2).
struct Bytes<'a> {
    bytes: Cow<'a, [u8]>,
    segments: Vec<Segment>,
    _charge: Option<RetainedCharge>,
}

impl Bytes<'_> {
    fn provenance(&self, span: ByteSpan) -> Provenance {
        let at = self
            .segments
            .partition_point(|s| s.start <= span.start)
            .saturating_sub(1);
        let Some(segment) = self.segments.get(at) else {
            return Provenance::default();
        };
        let local = ByteSpan {
            start: span.start - segment.start,
            end: span.end.saturating_sub(segment.start),
        };
        Provenance::at(segment.data)
            .with_object(segment.stream)
            .with_decoded(DecodedSpan {
                stream: segment.stream,
                span: local,
            })
    }

    fn malformed(&self, error: &SyntaxError) -> IncompleteReason {
        IncompleteReason::Malformed {
            at: self.provenance(ByteSpan {
                start: error.offset,
                end: error.offset,
            }),
            detail: error.detail,
        }
    }
}

fn exhausted(e: strictpdf_core::Exhausted) -> IncompleteReason {
    IncompleteReason::BudgetExhausted { resource: e.kind }
}

fn decode<'a>(
    document: &Document<'a>,
    unit: &Unit,
    budget: &mut WorkBudget,
) -> Result<Bytes<'a>, IncompleteReason> {
    let mut parts = Vec::with_capacity(unit.streams.len());
    for object in &unit.streams {
        let access = document
            .stream(object, budget)
            .ok_or(IncompleteReason::Unsupported {
                feature: "content stream that is not a stream",
            })?;
        match document.decode(&access, budget) {
            Decoded::Data(data) => parts.push(data),
            Decoded::Unsupported { .. } => {
                return Err(IncompleteReason::Unsupported {
                    feature: "content stream filter StrictPDF does not decode",
                });
            }
            Decoded::Invalid { detail, at } => {
                return Err(IncompleteReason::Malformed { at, detail });
            }
            Decoded::Incomplete(reason) => return Err(reason),
            _ => {
                return Err(IncompleteReason::Unsupported {
                    feature: "content stream decoding",
                });
            }
        }
    }
    if let [_] = parts.as_slice() {
        let part = parts.remove(0);
        let segments = vec![Segment {
            start: 0,
            stream: part.stream,
            data: part.data,
        }];
        return Ok(Bytes {
            bytes: part.bytes,
            segments,
            _charge: None,
        });
    }
    let total: usize = parts.iter().map(|p| p.bytes.len() + 1).sum();
    let charge = budget.retain(total).map_err(exhausted)?;
    let mut bytes = Vec::with_capacity(total);
    let mut segments = Vec::with_capacity(parts.len());
    for part in parts {
        segments.push(Segment {
            start: bytes.len(),
            stream: part.stream,
            data: part.data,
        });
        bytes.extend_from_slice(&part.bytes);
        bytes.push(b'\n');
    }
    Ok(Bytes {
        bytes: Cow::Owned(bytes),
        segments,
        _charge: Some(charge),
    })
}

/// Scans one unit. On error nothing is recorded for the unit except the
/// undefined operators and inline images already seen.
pub(super) fn scan(
    document: &Document<'_>,
    unit: &Unit,
    out: &mut Output,
    budget: &mut WorkBudget,
) -> Result<(), IncompleteReason> {
    if !matches!(
        unit.context,
        ContentContext::TilingPattern | ContentContext::Type3Glyph
    ) && let Some(owner) = unit.owner.body.as_dictionary()
    {
        let mut colour = Tracker::new(document, unit.resources.as_deref(), unit.context.clone());
        let result = colour.group(
            owner,
            unit.owner.origin.provenance(),
            &mut out.profiles,
            &mut out.colour,
            budget,
        );
        out.colour_gap(result)?;
    }
    let Some(first) = unit.streams.first() else {
        // A page without `/Contents` paints nothing: complete, and empty.
        if let ContentContext::Page { .. } = unit.context {
            let paint =
                PaintTracker::new(document, unit.resources.as_deref(), unit.context.clone());
            let id = unit.owner.origin.id;
            out.transparency
                .insert(&unit.context, id, paint.transparency);
            out.overprint.insert(&unit.context, id, paint.overprint);
            out.resources.insert(&unit.context, id, paint.resources);
        }
        return Ok(());
    };
    let bytes = decode(document, unit, budget)?;
    let input: &[u8] = &bytes.bytes;
    let mut parser =
        ContentParser::new(input, ContentLimits::default()).map_err(|e| bytes.malformed(&e))?;
    let mut operations = 0usize;
    let mut depth = 0usize;
    let mut max_nesting = 0usize;
    let mut unmatched_restores = 0usize;
    let mut compatibility = 0usize;
    let mut colour = Tracker::new(document, unit.resources.as_deref(), unit.context.clone());
    let mut text = TextTracker::new(document, unit.resources.as_deref(), unit.context.clone());
    let mut paint = PaintTracker::new(document, unit.resources.as_deref(), unit.context.clone());
    loop {
        budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
        let item = match parser.next_item() {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(error) => return Err(bytes.malformed(&error)),
        };
        operations += 1;
        match item {
            ContentItem::Operation(operation) => {
                for operand in &operation.operands {
                    out.syntax.value(operand, &|span| bytes.provenance(span));
                }
                let result = colour.operation(
                    &operation.operator,
                    &operation.operands,
                    bytes.provenance(operation.operator_span),
                    &mut out.profiles,
                    &mut out.colour,
                    budget,
                );
                out.colour_gap(result)?;
                let result = text.operation(
                    &operation.operator,
                    &operation.operands,
                    bytes.provenance(operation.operator_span),
                    &mut out.text_shows,
                    budget,
                );
                gap(&mut out.text_gap, result)?;
                let result = paint.operation(
                    &operation.operator,
                    &operation.operands,
                    bytes.provenance(operation.operator_span),
                    budget,
                );
                gap(&mut out.paint_gap, result)?;
                match operation.operator.as_slice() {
                    b"q" => {
                        depth += 1;
                        max_nesting = max_nesting.max(depth);
                    }
                    b"Q" => match depth.checked_sub(1) {
                        Some(d) => depth = d,
                        None => unmatched_restores += 1,
                    },
                    b"ri" => {
                        if let [operand] = operation.operands.as_slice()
                            && let Some(intent) = operand.as_name()
                        {
                            out.intents.push(Observation {
                                fact: RenderingIntentFact {
                                    intent: intent.to_vec(),
                                    source: IntentSource::Operator,
                                },
                                provenance: bytes.provenance(operation.operator_span),
                            });
                        }
                    }
                    b"DP" | b"MP"
                        if operation.operands.first().and_then(|o| o.as_name()) == Some(b"AF") =>
                    {
                        let property = match operation.operands.get(1) {
                            None => Ok(MarkProperty::None),
                            Some(operand) => match operand.as_name() {
                                Some(name) => {
                                    named_property(document, unit, name, budget).map(|array| {
                                        MarkProperty::Named {
                                            name: name.to_vec(),
                                            array,
                                        }
                                    })
                                }
                                None => Ok(MarkProperty::Inline),
                            },
                        };
                        match property {
                            Ok(property) => out.af_marks.push(Observation {
                                fact: AssociatedFileMarkFact {
                                    operator: operation.operator.clone(),
                                    property,
                                },
                                provenance: bytes.provenance(operation.operator_span),
                            }),
                            Err(reason) => gap(&mut out.af_gap, Err(reason))?,
                        }
                    }
                    b"BX" => compatibility += 1,
                    b"EX" => compatibility = compatibility.saturating_sub(1),
                    _ => {}
                }
                if !operators::is_defined(&operation.operator) {
                    out.undefined.push(Observation {
                        fact: UndefinedOperatorFact {
                            operator: operation.operator,
                            in_compatibility_section: compatibility > 0,
                        },
                        provenance: bytes.provenance(operation.operator_span),
                    });
                }
            }
            ContentItem::InlineImage(header) => {
                paint.inline_image(&header.entries, bytes.provenance(header.span));
                let result = colour.inline_image(
                    &header.entries,
                    bytes.provenance(header.span),
                    &mut out.profiles,
                    &mut out.colour,
                    budget,
                );
                out.colour_gap(result)?;
                for entry in header.entries.iter() {
                    out.syntax
                        .name(&entry.key, bytes.provenance(entry.key_span));
                    out.syntax
                        .value(&entry.value, &|span| bytes.provenance(span));
                }
                if let strictpdf_parser::Lookup::Unique(entry) = header.entries.get(b"Intent")
                    && let Some(intent) = entry.value.as_name()
                {
                    out.intents.push(Observation {
                        fact: RenderingIntentFact {
                            intent: intent.to_vec(),
                            source: IntentSource::InlineImage,
                        },
                        provenance: bytes.provenance(header.span),
                    });
                }
                out.inline_images.push(Observation {
                    fact: inline::fact(&header),
                    provenance: bytes.provenance(header.span),
                });
                let components = match inline::named_colour_space(&header) {
                    Some(name) => {
                        inline::components(document, unit.resources.as_deref(), name, budget)?
                    }
                    None => None,
                };
                let lookup = |_: &[u8]| components;
                let data = input.get(header.data_start..).unwrap_or_default();
                // Charges the work done finding the end, Flate included.
                let length =
                    inline_data_length(&header, data, &lookup, INLINE_INFLATE_LIMIT, budget)
                        .map_err(|error| match error {
                            InlineDataError::Invalid(detail) => IncompleteReason::Malformed {
                                at: bytes.provenance(header.span),
                                detail,
                            },
                            InlineDataError::Unsupported(feature) => {
                                IncompleteReason::Unsupported { feature }
                            }
                            InlineDataError::BudgetExhausted => IncompleteReason::BudgetExhausted {
                                resource: BudgetKind::Work,
                            },
                            _ => IncompleteReason::Unsupported {
                                feature: "inline image data",
                            },
                        })?;
                parser
                    .end_inline_image(header.data_start + length)
                    .map_err(|e| bytes.malformed(&e))?;
            }
        }
    }
    out.transparency
        .insert(&unit.context, first.origin.id, paint.transparency);
    out.overprint
        .insert(&unit.context, first.origin.id, paint.overprint);
    out.resources
        .insert(&unit.context, first.origin.id, paint.resources);
    out.streams.push(Observation {
        fact: ContentStreamFact {
            context: unit.context.clone(),
            streams: unit.streams.iter().map(|o| o.origin.id).collect(),
            operations,
            max_nesting,
            open_at_end: depth,
            unmatched_restores,
        },
        provenance: first.origin.provenance(),
    });
    Ok(())
}

/// Whether the `/Properties` resource `name` of the stream is an array;
/// `None` when the resources do not have it.
fn named_property(
    document: &Document<'_>,
    unit: &Unit,
    name: &[u8],
    budget: &mut WorkBudget,
) -> Result<Option<bool>, IncompleteReason> {
    let Some(scope) = unit.resources.as_deref() else {
        return Ok(None);
    };
    let resources = scope.resources();
    let value = match document.resource_category(&resources, ResourceCategory::Properties, budget) {
        CategoryLookup::Present(value) => value,
        CategoryLookup::Incomplete(reason) => return Err(reason),
        _ => return Ok(None),
    };
    let Some(dictionary) = value.value.value().as_dictionary() else {
        return Ok(None);
    };
    match document.field(dictionary, name, budget) {
        Field::Present(_, Deref::Value(v)) => Ok(Some(v.value().as_array().is_some())),
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => Err(reason),
        _ => Ok(None),
    }
}
