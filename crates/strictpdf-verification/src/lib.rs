//! Document to verified facts with provenance. Produces observations, never
//! pass/fail judgements, and is independent of any conformance profile.
//!
//! A fact here should make sense to someone who has never heard of PDF/A:
//! "the header declares PDF 1.7", "the file trailer has no `/ID`", "the
//! Catalog's `/Metadata` is a stream". Profiles decide what those mean.
//!
//! See `docs/ARCHITECTURE.md` section 4.5.
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

mod attachments;
mod colour;
mod content;
mod evidence;
mod files;
mod interactive;
mod lookup;
mod metadata;
mod optional_content;
mod pages;
mod physical;
mod signatures;
mod structure;
mod syntax;
mod xmp;

pub use attachments::{ContentData, EmbeddedFileContent, text_string};
pub use colour::icc::IccHeader;
pub use colour::output_intents::{IntentSubtype, OutputIntentFact, OutputProfile};
pub use content::colour::{ColourSource, ColourSpaceUse, ColourUseFact, DeviceFamily};
pub use content::fonts::{
    CMapMappings, CMapProgram, CffCharset, CffEncoding, CffFacts, CharProc, CidRange, CidSet,
    CidSystemInfo, CidToGidMap, CidWidths, CmapSubtable, Differences, DifferencesItem,
    FontDescriptorFact, FontEncoding, FontFact, FontFileFact, FontFileKey, FontKey, FontProgram,
    FontRole, ReferencedCMap, SfntFacts, Type1Facts, Width,
};
pub use content::glyph_list::in_adobe_glyph_list;
pub use content::glyphs::GlyphFact;
pub use content::graphics::{
    ExtGStateFact, FormEntries, HalftoneFact, ImageEntries, ImageRole, IntentSource, JpxData,
    RenderingIntentFact, XObjectFact,
};
pub use content::inherited::InheritedResourceFact;
pub use content::jpx::JpxHeader;
pub use content::overprint::CmykOverprintFact;
pub use content::spot::{ObjectShape, SpotColourFact, SpotSpace};
pub use content::text::TextShowFact;
pub use content::transparency::PageTransparencyFact;
pub use content::{
    AssociatedFileMarkFact, ContentContext, ContentStreamFact, InlineFilters, InlineFlag,
    InlineImageFact, MarkProperty, UndefinedOperatorFact,
};
pub use evidence::{EvidenceRequest, EvidenceSet, FactKind, Facts, Observation, Verifier};
pub use files::{EmbeddedFileFact, EmbeddedFileParams, FileSpecFact, ParamsDetail};
pub use interactive::{
    AcroFormEntries, ActionFact, ActionSource, AdditionalActionsFact, AdditionalActionsHolder,
    AnnotationFact, AnnotationFlags, Appearance, FormFieldFact, InteractiveFormFact, NameEntry,
    NormalAppearance,
};
pub use metadata::CatalogMetadataFact;
pub use optional_content::{
    CatalogFeaturesFact, ConfigPosition, OptionalContentConfigFact, PresentationStepsFact,
};
pub use pages::{PageBox, PageBoxFact};
pub use physical::Eol;
pub use physical::census::ObjectCountFact;
pub use physical::file_end::FileEndFact;
pub use physical::file_id::{FileId, FileIdFact};
pub use physical::framing::{Gap, ObjectFramingFact};
pub use physical::header::{HeaderCommentFact, HeaderFact};
pub use physical::history::{EncryptionFact, PermanentIdChange};
pub use physical::stop::{ParseStopFact, StructuralDefect};
pub use physical::streams::{
    CryptFilterName, DeclaredFilters, ExternalKey, FilterStage, StreamDeclarationFact,
    StreamFramingFact,
};
pub use physical::xref::XrefKeywordFact;
pub use signatures::{ExpectedByteRange, PermissionsFact, PkcsData, SignatureFact};
pub use structure::{StructureNameFact, StructureNameRole};
pub use syntax::SyntaxNote;
pub use xmp::{XmpArrayKind, XmpNode, XmpPacket, XmpPacketFact, XmpReading, XmpValue};
