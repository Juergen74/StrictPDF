//! Whether a page paints with transparency (ISO 32000-1 §11), as veraPDF
//! decides it for `PDPage.containsTransparency`.
//!
//! Each content stream is followed from a fresh transparency state (veraPDF
//! does not inherit it into forms, glyphs or patterns either): `gs` sets
//! the soft mask, blend mode and the stroking and non-stroking alpha, `q`
//! and `Q` save and restore them. At a painting operator the state counts
//! as transparent when it has a soft mask dictionary, a blend mode other
//! than `/Normal`, or, for the parts the operator paints, an alpha below 1.
//! What the operator paints with also counts: a Form XObject with a
//! transparency group or transparent content, an image with a soft mask
//! (`/SMask` stream or `/SMaskInData` above 0), a tiling pattern with
//! transparent content, and the glyphs of a Type 3 font.
//!
//! One simplification: a Type 3 font counts when any of its glyph
//! procedures is transparent, whichever character codes the text shows.

use std::collections::{HashMap, HashSet};

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{Document, PageTreeLimits, Resolution};
use strictpdf_parser::{Value, ValueKind};

use super::fonts::FontKey;
use super::paint::{Gathered, Painted, StreamTransparency, value_of};
use crate::{Facts, Observation};

/// The transparency of one page: its content and its annotations'
/// appearances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTransparencyFact {
    /// Index of the page in document order.
    pub page: usize,
    /// Something on the page is painted with transparency.
    pub transparency: bool,
    /// The page's `/Group` dictionary has a non-null `/CS`.
    pub group_colour_space: bool,
}

/// How far the judgement got.
enum Verdict {
    Transparent,
    Opaque,
    Unknown(IncompleteReason),
}

struct Judge<'g, 'd, 'a> {
    document: &'d Document<'a>,
    gathered: &'g Gathered<StreamTransparency>,
    type3_glyphs: &'g HashMap<FontKey, Vec<ObjRef>>,
    memo: HashMap<Painted, bool>,
    /// What is being judged now; a loop back counts as opaque, as in
    /// veraPDF.
    active: HashSet<Painted>,
    gap: Option<IncompleteReason>,
}

impl Judge<'_, '_, '_> {
    fn stream(&mut self, stream: &StreamTransparency, budget: &mut WorkBudget) -> bool {
        if stream.direct {
            return true;
        }
        let mut painted: Vec<&Painted> = stream.painted.iter().collect();
        painted.sort_by_key(|p| format!("{p:?}"));
        painted.into_iter().any(|p| self.painted(p, budget))
    }

    fn object_stream(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        match self.gathered.streams.get(&object) {
            Some(stream) => self.stream(stream, budget),
            None => {
                self.gap.get_or_insert(IncompleteReason::Unsupported {
                    feature: "content stream that could not be scanned",
                });
                false
            }
        }
    }

    fn painted(&mut self, painted: &Painted, budget: &mut WorkBudget) -> bool {
        if let Some(&known) = self.memo.get(painted) {
            return known;
        }
        if !self.active.insert(painted.clone()) {
            return false;
        }
        let verdict = match painted {
            Painted::XObject(object) => self.xobject(*object, budget),
            Painted::Pattern(object) => self.object_stream(*object, budget),
            Painted::Type3(font) => match self.type3_glyphs.get(font) {
                Some(glyphs) => {
                    let glyphs = glyphs.clone();
                    glyphs.into_iter().any(|g| self.object_stream(g, budget))
                }
                None => false,
            },
        };
        self.active.remove(painted);
        self.memo.insert(painted.clone(), verdict);
        verdict
    }

    fn xobject(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        self.decide(object, false, budget)
    }

    /// An annotation appearance: a form, whatever its `/Subtype`.
    fn appearance(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        self.decide(object, true, budget)
    }

    fn decide(&mut self, object: ObjRef, appearance: bool, budget: &mut WorkBudget) -> bool {
        match self.xobject_entries(object, appearance, budget) {
            Verdict::Transparent => true,
            Verdict::Opaque => false,
            Verdict::Unknown(reason) => {
                self.gap.get_or_insert(reason);
                false
            }
        }
    }

    fn xobject_entries(
        &mut self,
        object: ObjRef,
        appearance: bool,
        budget: &mut WorkBudget,
    ) -> Verdict {
        let document = self.document;
        let resolved = match document.resolve(object, budget) {
            Resolution::Object(resolved) => resolved,
            Resolution::Incomplete(reason) => return Verdict::Unknown(reason),
            _ => return Verdict::Opaque,
        };
        let Some(dictionary) = resolved.body.as_dictionary() else {
            return Verdict::Opaque;
        };
        let read =
            |key: &[u8], budget: &mut WorkBudget| value_of(document, dictionary, key, budget);
        let subtype = match read(b"Subtype", budget) {
            Ok(v) => v.and_then(|v| v.value().as_name().map(<[u8]>::to_vec)),
            Err(reason) => return Verdict::Unknown(reason),
        };
        let subtype = if appearance {
            Some(b"Form".to_vec())
        } else {
            subtype
        };
        match subtype.as_deref() {
            Some(b"Image") => {
                let mask = match read(b"SMask", budget) {
                    Ok(v) => v.is_some_and(|v| v.object().is_some_and(|o| o.stream.is_some())),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                let in_data = match read(b"SMaskInData", budget) {
                    Ok(v) => v.is_some_and(|v| match &v.value().kind {
                        ValueKind::Integer(n) | ValueKind::Real(n) => {
                            n.as_f64().is_some_and(|n| n > 0.0)
                        }
                        _ => false,
                    }),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                if mask || in_data {
                    Verdict::Transparent
                } else {
                    Verdict::Opaque
                }
            }
            Some(b"Form") => {
                let group = match read(b"Group", budget) {
                    Ok(v) => v.map(|v| v.value().clone()),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                if let Some(group) = group.as_ref().and_then(Value::as_dictionary) {
                    match value_of(document, group, b"S", budget) {
                        Ok(Some(s)) if s.value().as_name() == Some(b"Transparency".as_slice()) => {
                            return Verdict::Transparent;
                        }
                        Err(reason) => return Verdict::Unknown(reason),
                        _ => {}
                    }
                }
                if self.object_stream(object, budget) {
                    Verdict::Transparent
                } else {
                    Verdict::Opaque
                }
            }
            _ => Verdict::Opaque,
        }
    }
}

/// The transparency of every page, once all streams are scanned.
pub(super) fn pages(
    document: &Document<'_>,
    gathered: &Gathered<StreamTransparency>,
    appearances: &[(usize, ObjRef)],
    type3_glyphs: &HashMap<FontKey, Vec<ObjRef>>,
    completeness: &Completeness,
    budget: &mut WorkBudget,
) -> Facts<PageTransparencyFact> {
    let tree = document.page_tree(PageTreeLimits::default(), budget);
    let mut judge = Judge {
        document,
        gathered,
        type3_glyphs,
        memo: HashMap::new(),
        active: HashSet::new(),
        gap: None,
    };
    let mut observations = Vec::new();
    for index in 0..tree.pages.len() {
        let Some(page) = tree.page(index) else {
            continue;
        };
        let Some(dictionary) = page.object.body.as_dictionary() else {
            continue;
        };
        let group_colour_space = match value_of(document, dictionary, b"Group", budget) {
            Ok(Some(group)) => match group.value().as_dictionary() {
                Some(group) => match value_of(document, group, b"CS", budget) {
                    Ok(cs) => cs.is_some(),
                    Err(reason) => {
                        judge.gap.get_or_insert(reason);
                        false
                    }
                },
                None => false,
            },
            Ok(None) => false,
            Err(reason) => {
                judge.gap.get_or_insert(reason);
                false
            }
        };
        let content = match gathered.pages.get(&index) {
            Some(stream) => judge.stream(stream, budget),
            None => {
                judge.gap.get_or_insert(IncompleteReason::Unsupported {
                    feature: "page content that could not be scanned",
                });
                false
            }
        };
        let transparency = content
            || appearances
                .iter()
                .filter(|(p, _)| *p == index)
                .any(|(_, object)| judge.appearance(*object, budget));
        observations.push(Observation {
            fact: PageTransparencyFact {
                page: index,
                transparency,
                group_colour_space,
            },
            provenance: page.object.origin.provenance(),
        });
    }
    let completeness = match (&tree.completeness, completeness, judge.gap) {
        (Completeness::Incomplete(reason), _, _) | (_, Completeness::Incomplete(reason), _) => {
            Completeness::Incomplete(reason.clone())
        }
        (_, _, Some(reason)) => Completeness::Incomplete(reason),
        _ => Completeness::Complete,
    };
    Facts {
        observations,
        completeness,
    }
}
