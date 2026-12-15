//! Content streams (ISO 32000-1 §7.8, §8): where they are, and what their
//! operators do to the facts later families need.
//!
//! The 0.8 content interpreter was one 13.5k-line module that found
//! streams, interpreted them and judged them at once. Here it is split:
//!
//! - [`discovery`] finds every content stream reachable from the pages
//!   (page contents, Form XObjects, tiling patterns, Type 3 glyphs,
//!   annotation appearances, soft-mask groups) with the resource
//!   dictionary it runs against;
//! - [`scan`] decodes and tokenizes one stream and keeps per-stream state
//!   (graphics-state nesting, compatibility sections, inline images);
//! - [`operators`] and [`inline`] hold the tables and the inline image
//!   reading they need.
//!
//! Every stream is scanned once, whichever way it was reached.

mod cff;
mod cff_predefined;
pub(crate) mod colour;
mod discovery;
mod encodings;
pub(crate) mod fonts;
pub(crate) mod glyph_list;
mod glyph_list_names;
pub(crate) mod glyphs;
pub(crate) mod graphics;
pub(crate) mod inherited;
mod inline;
pub(crate) mod jpx;
mod operators;
pub(crate) mod overprint;
mod paint;
mod reached;
mod scan;
pub(crate) mod sfnt;
pub(crate) mod spot;
pub(crate) mod text;
pub(crate) mod transparency;
mod type1;

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::Document;

use crate::{Facts, Observation};

/// How a content stream is used.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ContentContext {
    /// The `/Contents` of page `index` (0-based), all its streams together.
    Page { index: usize },
    /// A Form XObject.
    Form,
    /// A tiling pattern (`/PatternType 1`).
    TilingPattern,
    /// A glyph of a Type 3 font.
    Type3Glyph,
    /// An annotation appearance stream.
    Appearance,
    /// The group of a soft mask in an ExtGState.
    SoftMaskGroup,
}

/// One content stream (for a page: all its `/Contents` streams, which ISO
/// 32000-1 §7.8.2 treats as one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentStreamFact {
    pub context: ContentContext,
    /// The stream objects, in order.
    pub streams: Vec<ObjRef>,
    pub operations: usize,
    /// The deepest `q` nesting reached.
    pub max_nesting: usize,
    /// `q` left open at the end.
    pub open_at_end: usize,
    /// `Q` without a matching `q`.
    pub unmatched_restores: usize,
}

/// An operator ISO 32000-1 Annex A does not define.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndefinedOperatorFact {
    pub operator: Vec<u8>,
    /// Inside a `BX` … `EX` compatibility section.
    pub in_compatibility_section: bool,
}

/// A marked-content point (`DP` or `MP`) with the tag `/AF`. ISO 19005-3
/// Annex E.5: content is associated with files only by `BDC` … `EMC`
/// whose property list is an array of file specifications; `DP` and `MP`
/// must not be used for that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssociatedFileMarkFact {
    /// `DP` or `MP`.
    pub operator: Vec<u8>,
    pub property: MarkProperty,
}

/// The property list operand of a marked-content point.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarkProperty {
    /// `MP`: no property list.
    None,
    /// A dictionary written in the content stream.
    Inline,
    /// A name in the `/Properties` resources, and whether its value is an
    /// array (the form Annex E.5 gives a list of file specifications).
    /// `None` when the name is not in the resources.
    Named { name: Vec<u8>, array: Option<bool> },
}

/// A value of an inline image header that should be a boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum InlineFlag {
    Absent,
    Value(bool),
    /// Present but not a boolean, or given twice.
    Malformed,
}

/// The filter declaration of an inline image (`/F` or `/Filter`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InlineFilters {
    /// Names as written (abbreviations kept), in order.
    Names(Vec<Vec<u8>>),
    /// Not a name or an array of names, or given twice.
    Malformed,
}

/// An inline image (`BI` … `ID` … `EI`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImageFact {
    pub filters: InlineFilters,
    /// `/I` or `/Interpolate`.
    pub interpolate: InlineFlag,
}

/// The content facts, collected in one pass.
#[derive(Debug)]
pub(crate) struct ContentFacts {
    pub streams: Facts<ContentStreamFact>,
    pub undefined_operators: Facts<UndefinedOperatorFact>,
    pub inline_images: Facts<InlineImageFact>,
    /// Notable operand values; merged into the object syntax census.
    pub syntax: Facts<crate::SyntaxNote>,
    pub colour: Facts<colour::ColourUseFact>,
    pub spot_colours: Facts<spot::SpotColourFact>,
    pub xobjects: Facts<graphics::XObjectFact>,
    pub ext_gstates: Facts<graphics::ExtGStateFact>,
    pub intents: Facts<graphics::RenderingIntentFact>,
    pub fonts: Facts<fonts::FontFact>,
    pub text_shows: Facts<text::TextShowFact>,
    pub page_transparency: Facts<transparency::PageTransparencyFact>,
    pub cmyk_overprint: Facts<overprint::CmykOverprintFact>,
    pub inherited_resources: Facts<inherited::InheritedResourceFact>,
    pub glyphs: Facts<glyphs::GlyphFact>,
    pub associated_file_marks: Facts<AssociatedFileMarkFact>,
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> ContentFacts {
    let mut out = scan::Output::default();
    // Scan gaps make content facts incomplete; walk gaps make every
    // family incomplete, resource facts included.
    let mut scan_gap: Option<IncompleteReason> = None;
    let mut walk_gap: Option<IncompleteReason> = None;
    let mut walker = discovery::Walker::new(document);
    if let Err(reason) = walker.start(budget) {
        walk_gap = Some(reason);
    }
    let stops =
        |reason: &IncompleteReason| matches!(reason, IncompleteReason::BudgetExhausted { .. });
    while let Some(unit) = walker.next_unit() {
        // A stream that cannot be scanned still has resources to follow.
        if let Err(reason) = scan::scan(document, &unit, &mut out, budget) {
            if stops(&reason) {
                walk_gap.get_or_insert(reason);
                break;
            }
            scan_gap.get_or_insert(reason);
        }
        if let Err(reason) = walker.expand(&unit, budget) {
            let stop = stops(&reason);
            walk_gap.get_or_insert(reason);
            if stop {
                break;
            }
        }
    }
    if let Some(reason) = walker.take_problem() {
        walk_gap.get_or_insert(reason);
    }
    let completeness = match walk_gap.clone().or(scan_gap) {
        Some(reason) => Completeness::Incomplete(reason),
        None => Completeness::Complete,
    };
    let mut graphics = graphics::GraphicsOutput::default();
    if let Err(reason) = graphics.collect(document, &walker.found, budget) {
        walk_gap.get_or_insert(reason);
    }
    let mut fonts = fonts::FontsOutput::default();
    if let Err(reason) = fonts.collect(document, &walker.found, budget) {
        walk_gap.get_or_insert(reason);
    }
    let fonts_completeness = match walk_gap.clone().or(fonts.gap.take()) {
        Some(reason) => Completeness::Incomplete(reason),
        None => Completeness::Complete,
    };
    let graphics_completeness = match walk_gap.or(graphics.gap.take()) {
        Some(reason) => Completeness::Incomplete(reason),
        None => Completeness::Complete,
    };
    out.intents.append(&mut graphics.intents);
    let transparency_completeness = match out.paint_gap.clone() {
        Some(reason) if completeness.is_complete() => Completeness::Incomplete(reason),
        _ => completeness.clone(),
    };
    let page_transparency = transparency::pages(
        document,
        &out.transparency,
        &walker.appearances,
        &walker.type3_glyphs,
        &transparency_completeness,
        budget,
    );
    let cmyk_overprint = overprint::collect(
        document,
        &out.overprint,
        &walker.type3_glyphs,
        &transparency_completeness,
        budget,
    );
    let inherited_resources = inherited::collect(
        document,
        &out.resources,
        &inherited::Inputs {
            page_resources: &walker.page_resources,
            explicit: &walker.explicit,
            appearances: &walker.appearances,
            type3_glyphs: &walker.type3_glyphs,
        },
        &transparency_completeness,
        budget,
    );
    // What content does counts only in content that is run (TN0010 A010):
    // undefined operators and colour use. Page content is always run;
    // `explicit` knows every other stream.
    let reached = reached::streams(&out.resources, &walker.appearances, &walker.type3_glyphs);
    let run = |provenance: &strictpdf_core::Provenance| {
        provenance.object.is_none_or(|stream| {
            !walker.explicit.contains_key(&stream) || reached.contains(&stream)
        })
    };
    out.undefined.retain(|o| run(&o.provenance));
    out.af_marks.retain(|o| run(&o.provenance));
    out.colour.uses.retain(|o| run(&o.provenance));
    out.colour.spots.retain(|o| run(&o.provenance));
    let colour_completeness = match out.colour_gap.take() {
        Some(reason) if completeness.is_complete() => Completeness::Incomplete(reason),
        _ => completeness.clone(),
    };
    let fonts = Facts {
        observations: fonts.fonts,
        completeness: fonts_completeness,
    };
    let text_shows = Facts {
        observations: out.text_shows,
        completeness: match out.text_gap {
            Some(reason) if completeness.is_complete() => Completeness::Incomplete(reason),
            _ => completeness.clone(),
        },
    };
    let glyphs = glyphs::collect(&fonts, &text_shows);
    let facts = |observations: Vec<Observation<_>>| Facts {
        observations,
        completeness: completeness.clone(),
    };
    ContentFacts {
        streams: facts(out.streams),
        undefined_operators: Facts {
            observations: out.undefined,
            completeness: completeness.clone(),
        },
        associated_file_marks: Facts {
            observations: out.af_marks,
            completeness: match out.af_gap {
                Some(reason) if completeness.is_complete() => Completeness::Incomplete(reason),
                _ => completeness.clone(),
            },
        },
        inline_images: Facts {
            observations: out.inline_images,
            completeness: completeness.clone(),
        },
        syntax: Facts {
            observations: out.syntax.notes,
            completeness: completeness.clone(),
        },
        colour: Facts {
            observations: out.colour.uses,
            completeness: colour_completeness.clone(),
        },
        spot_colours: Facts {
            observations: out.colour.spots,
            completeness: colour_completeness,
        },
        xobjects: Facts {
            observations: graphics.xobjects,
            completeness: graphics_completeness.clone(),
        },
        ext_gstates: Facts {
            observations: graphics.ext_gstates,
            completeness: graphics_completeness.clone(),
        },
        intents: Facts {
            observations: out.intents,
            completeness: graphics_completeness,
        },
        fonts,
        page_transparency,
        cmyk_overprint,
        inherited_resources,
        glyphs,
        text_shows,
    }
}
