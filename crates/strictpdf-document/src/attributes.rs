//! Inherited page attributes (ISO 32000-1 §7.7.3.4) and page boundaries
//! (§14.11.2).

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_parser::{DictionaryEntry, Value, ValueKind};

use crate::{Deref, Document, Field, ObjectOrigin, PageTree, ValueRef};

/// The page attributes a Page may inherit from its ancestors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Inheritable {
    Resources,
    MediaBox,
    CropBox,
    Rotate,
}

impl Inheritable {
    pub fn key(self) -> &'static [u8] {
        match self {
            Self::Resources => b"Resources",
            Self::MediaBox => b"MediaBox",
            Self::CropBox => b"CropBox",
            Self::Rotate => b"Rotate",
        }
    }
}

/// An attribute value and the node that holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute<'t> {
    /// The node whose dictionary has the entry: the page itself or an
    /// ancestor. PDF/A treats these differently (TN0010 A002/A003), so it
    /// is always reported.
    pub holder: ObjRef,
    /// How the holder was reached; values written directly in it take
    /// their provenance from here.
    pub origin: ObjectOrigin,
    pub inherited: bool,
    pub entry: &'t DictionaryEntry,
    pub value: ValueRef<'t>,
    /// Provenance of the entry's value in the holder.
    pub provenance: Provenance,
}

/// The outcome of looking up an inheritable attribute.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AttributeLookup<'t> {
    Found(Attribute<'t>),
    /// Neither the page nor any ancestor has a non-null value.
    Absent,
    /// The nearest node with the key has it twice; inheritance stops.
    Duplicate {
        holder: ObjRef,
    },
    Incomplete(IncompleteReason),
}

/// A normalised rectangle: lower-left and upper-right corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub llx: f64,
    pub lly: f64,
    pub urx: f64,
    pub ury: f64,
}

impl Rect {
    /// Any two opposite corners (§7.9.5); the order is normalised.
    pub fn from_corners(a: [f64; 4]) -> Self {
        Self {
            llx: a[0].min(a[2]),
            lly: a[1].min(a[3]),
            urx: a[0].max(a[2]),
            ury: a[1].max(a[3]),
        }
    }

    pub fn width(&self) -> f64 {
        self.urx - self.llx
    }

    pub fn height(&self) -> f64 {
        self.ury - self.lly
    }

    /// The overlap of two rectangles, if they overlap.
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let r = Self {
            llx: self.llx.max(other.llx),
            lly: self.lly.max(other.lly),
            urx: self.urx.min(other.urx),
            ury: self.ury.min(other.ury),
        };
        (r.llx <= r.urx && r.lly <= r.ury).then_some(r)
    }
}

/// A page boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PageBox {
    MediaBox,
    CropBox,
    BleedBox,
    TrimBox,
    ArtBox,
}

/// A page boundary as declared, and the rectangle in effect.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BoxValue {
    /// Declared on the page or (MediaBox, CropBox) inherited. `effective`
    /// is the rectangle clipped to the MediaBox (§14.11.2), `None` when it
    /// lies outside it; `declared` keeps the original value.
    Declared {
        declared: Rect,
        effective: Option<Rect>,
        holder: ObjRef,
        provenance: Provenance,
    },
    /// Not declared; the default applies (CropBox: MediaBox; others:
    /// CropBox). `effective` is `None` when the default is unavailable.
    Default {
        effective: Option<Rect>,
    },
    /// Required but absent (MediaBox).
    Missing,
    /// Not an array of four numbers.
    Malformed {
        holder: ObjRef,
        provenance: Provenance,
    },
    Incomplete(IncompleteReason),
}

impl BoxValue {
    pub fn effective(&self) -> Option<Rect> {
        match self {
            Self::Declared { effective, .. } | Self::Default { effective } => *effective,
            _ => None,
        }
    }
}

impl<'a> Document<'a> {
    /// Looks up `attribute` for the page at `index` of `tree`: on the page,
    /// then on each ancestor, nearest first. A `null` value counts as
    /// absent (§7.3.7) and inheritance goes on.
    pub fn page_attribute<'t>(
        &self,
        tree: &'t PageTree,
        index: usize,
        attribute: Inheritable,
        budget: &mut WorkBudget,
    ) -> AttributeLookup<'t> {
        let Some(&node) = tree.pages.get(index) else {
            return AttributeLookup::Incomplete(IncompleteReason::Unsupported {
                feature: "page index outside the page tree",
            });
        };
        for (depth, holder) in tree.lineage(node).enumerate() {
            let origin = holder.object.origin;
            match self.field(holder.dictionary(), attribute.key(), budget) {
                Field::Absent | Field::Present(_, Deref::Null(_)) => {}
                Field::Present(entry, Deref::Value(value)) => {
                    return AttributeLookup::Found(Attribute {
                        holder: origin.id,
                        origin,
                        inherited: depth > 0,
                        entry,
                        value,
                        provenance: origin.provenance_of(entry.value.span),
                    });
                }
                Field::Duplicate(..) => {
                    return AttributeLookup::Duplicate { holder: origin.id };
                }
                Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                    return AttributeLookup::Incomplete(reason);
                }
            }
        }
        AttributeLookup::Absent
    }

    /// The page boundary `kind` of the page at `index` (§14.11.2).
    pub fn page_box(
        &self,
        tree: &PageTree,
        index: usize,
        kind: PageBox,
        budget: &mut WorkBudget,
    ) -> BoxValue {
        let media = match self.page_attribute(tree, index, Inheritable::MediaBox, budget) {
            AttributeLookup::Found(found) => match self.rect(&found, budget) {
                BoxValue::Declared {
                    declared,
                    holder,
                    provenance,
                    ..
                } => BoxValue::Declared {
                    declared,
                    effective: Some(declared),
                    holder,
                    provenance,
                },
                other => other,
            },
            AttributeLookup::Absent => BoxValue::Missing,
            AttributeLookup::Duplicate { holder } => BoxValue::Malformed {
                holder,
                provenance: Provenance::default().with_object(holder),
            },
            AttributeLookup::Incomplete(reason) => BoxValue::Incomplete(reason),
        };
        let media_rect = match &media {
            BoxValue::Declared { declared, .. } => Some(*declared),
            _ => None,
        };
        let clip = |value: BoxValue| match value {
            BoxValue::Declared {
                declared,
                holder,
                provenance,
                ..
            } => BoxValue::Declared {
                declared,
                effective: media_rect.and_then(|m| declared.intersect(&m)),
                holder,
                provenance,
            },
            other => other,
        };
        match kind {
            PageBox::MediaBox => media,
            PageBox::CropBox => {
                match self.page_attribute(tree, index, Inheritable::CropBox, budget) {
                    AttributeLookup::Found(found) => clip(self.rect(&found, budget)),
                    AttributeLookup::Absent => BoxValue::Default {
                        effective: media_rect,
                    },
                    AttributeLookup::Duplicate { holder } => BoxValue::Malformed {
                        holder,
                        provenance: Provenance::default().with_object(holder),
                    },
                    AttributeLookup::Incomplete(reason) => BoxValue::Incomplete(reason),
                }
            }
            PageBox::BleedBox | PageBox::TrimBox | PageBox::ArtBox => {
                let key: &[u8] = match kind {
                    PageBox::BleedBox => b"BleedBox",
                    PageBox::TrimBox => b"TrimBox",
                    _ => b"ArtBox",
                };
                let Some(page) = tree.page(index) else {
                    return BoxValue::Incomplete(IncompleteReason::Unsupported {
                        feature: "page index outside the page tree",
                    });
                };
                let origin = page.object.origin;
                match self.field(page.dictionary(), key, budget) {
                    Field::Absent | Field::Present(_, Deref::Null(_)) => BoxValue::Default {
                        effective: self
                            .page_box(tree, index, PageBox::CropBox, budget)
                            .effective(),
                    },
                    Field::Present(entry, Deref::Value(value)) => clip(self.rect(
                        &Attribute {
                            holder: origin.id,
                            origin,
                            inherited: false,
                            entry,
                            value,
                            provenance: origin.provenance_of(entry.value.span),
                        },
                        budget,
                    )),
                    Field::Duplicate(..) => BoxValue::Malformed {
                        holder: origin.id,
                        provenance: origin.provenance(),
                    },
                    Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                        BoxValue::Incomplete(reason)
                    }
                }
            }
        }
    }

    /// Reads a rectangle: an array of four numbers, each possibly indirect.
    fn rect(&self, found: &Attribute<'_>, budget: &mut WorkBudget) -> BoxValue {
        let malformed = || BoxValue::Malformed {
            holder: found.holder,
            provenance: found.provenance,
        };
        let Some(items) = found.value.value().as_array() else {
            return malformed();
        };
        let Ok(items) = <&[Value; 4]>::try_from(items) else {
            return malformed();
        };
        let mut corners = [0f64; 4];
        for (corner, item) in corners.iter_mut().zip(items) {
            let number = match self.deref(item, budget) {
                Deref::Value(value) => match &value.value().kind {
                    ValueKind::Integer(n) | ValueKind::Real(n) => n.as_f64(),
                    _ => None,
                },
                Deref::Null(_) => None,
                Deref::Incomplete(reason) => return BoxValue::Incomplete(reason),
            };
            match number {
                Some(n) if n.is_finite() => *corner = n,
                _ => return malformed(),
            }
        }
        BoxValue::Declared {
            declared: Rect::from_corners(corners),
            effective: None,
            holder: found.holder,
            provenance: found.provenance,
        }
    }
}
