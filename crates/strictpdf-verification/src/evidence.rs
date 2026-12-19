//! Requests for evidence and the facts collected for them.

use strictpdf_core::{Completeness, IncompleteReason, Provenance, WorkBudget};
use strictpdf_document::Document;
use strictpdf_parser::SyntaxError;

use crate::{
    ActionFact, AdditionalActionsFact, AnnotationFact, AssociatedFileMarkFact, CatalogFeaturesFact,
    CatalogMetadataFact, CmykOverprintFact, ColourUseFact, ContentStreamFact, EmbeddedFileFact,
    EncryptionFact, ExtGStateFact, FileEndFact, FileIdFact, FileSpecFact, FontFact, FormFieldFact,
    GlyphFact, HeaderCommentFact, HeaderFact, InheritedResourceFact, InlineImageFact,
    InteractiveFormFact, ObjectCountFact, ObjectFramingFact, OptionalContentConfigFact,
    OutputIntentFact, PageBoxFact, PageTransparencyFact, ParseStopFact, PermanentIdChange,
    PermissionsFact, PresentationStepsFact, RenderingIntentFact, SignatureFact, SpotColourFact,
    StreamDeclarationFact, StreamFramingFact, StructureNameFact, SyntaxNote, TextShowFact,
    UndefinedOperatorFact, XObjectFact, XmpPacketFact, XrefKeywordFact,
};

/// A family of facts that can be requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum FactKind {
    /// The `%PDF-x.y` header line.
    FileHeader,
    /// The file identifier (`/ID`) of the file trailer.
    FileIdentifier,
    /// The Catalog's `/Metadata` entry.
    CatalogMetadata,
    /// The comment line after the header.
    HeaderComment,
    /// What follows the final `%%EOF`.
    FileEnd,
    /// The line ending after each classic `xref` keyword.
    XrefKeywords,
    /// White space around each directly written indirect object.
    ObjectFraming,
    /// Object counts of the selected revision's cross-reference view.
    ObjectCount,
    /// Whether the trailer declares encryption.
    Encryption,
    /// Changes of the permanent file identifier across revisions.
    FileIdHistory,
    /// How every stream's data is delimited.
    StreamFraming,
    /// External-data keys and filters of every stream dictionary.
    StreamDeclarations,
    /// Every content stream reachable from the pages: nesting and size.
    ContentStreams,
    /// Operators in content streams that ISO 32000-1 Annex A does not
    /// define.
    UndefinedOperators,
    /// Inline images in content streams.
    InlineImages,
    /// Values in objects, trailers and content-stream operands beyond ISO
    /// 32000-1 Annex C limits,
    /// odd hexadecimal strings, names that are not UTF-8.
    ObjectSyntax,
    /// The Catalog's output intents and the headers of their profiles.
    OutputIntents,
    /// Device and ICC-based colour spaces content puts to use.
    ColourUse,
    /// The annotations of every page.
    Annotations,
    /// Every reachable action dictionary.
    Actions,
    /// The Catalog and pages that have an `/AA` entry.
    AdditionalActions,
    /// The fields of the interactive form.
    FormFields,
    /// The Catalog's `/AcroForm` and `/NeedsRendering`.
    InteractiveForm,
    /// Every reachable file specification dictionary.
    FileSpecifications,
    /// The embedded file streams of the file specifications.
    EmbeddedFiles,
    /// The optional content configuration dictionaries.
    OptionalContentConfigs,
    /// Alternate presentations and requirements in the Catalog.
    CatalogFeatures,
    /// Pages with presentation steps.
    PresentationSteps,
    /// Every XObject of a reachable resource dictionary, and image masks.
    XObjects,
    /// Every ExtGState of a reachable resource dictionary.
    ExtGStates,
    /// Rendering intent names in graphics states, content and images.
    RenderingIntents,
    /// Every XMP metadata stream, read as XMP.
    XmpPackets,
    /// Every font of a reachable resource dictionary, and Type 0
    /// descendants.
    Fonts,
    /// The fonts text-showing operators use, with their rendering modes.
    TextShows,
    /// Separation and DeviceN colour spaces content puts to use, and the
    /// Separation spaces of DeviceN `/Colorants`.
    SpotColours,
    /// The Catalog's permissions dictionary.
    Permissions,
    /// The signature dictionaries of signature fields.
    Signatures,
    /// The boundaries of every page.
    PageBoxes,
    /// The structure type names of the logical structure tree.
    StructureNames,
    /// Whether each page paints with transparency, and its group colour
    /// space.
    PageTransparency,
    /// Painted sides whose colour space is ICCBased CMYK, with the
    /// overprint state.
    CmykOverprint,
    /// Resource names content takes from resources not explicitly its own.
    InheritedResources,
    /// The glyphs text-showing operators use, per font and rendering mode.
    Glyphs,
    /// `DP` and `MP` marked-content points tagged `/AF` in content that
    /// is run (ISO 19005-3 Annex E.5).
    AssociatedFileMarks,
    /// The structural defect ISO 19005 names that stopped the parse, if
    /// one did.
    ParseStop,
}

impl FactKind {
    const fn bit(self) -> u64 {
        1 << (self as u32)
    }
}

/// A set of [`FactKind`]s. Only requested facts are collected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct EvidenceRequest {
    bits: u64,
}

impl EvidenceRequest {
    pub const fn none() -> Self {
        Self { bits: 0 }
    }

    pub const fn of(kind: FactKind) -> Self {
        Self { bits: kind.bit() }
    }

    pub const fn with(self, kind: FactKind) -> Self {
        Self {
            bits: self.bits | kind.bit(),
        }
    }

    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    pub const fn contains(self, kind: FactKind) -> bool {
        self.bits & kind.bit() != 0
    }
}

/// One fact and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<T> {
    pub fact: T,
    pub provenance: Provenance,
}

/// The facts of one kind. An empty list with `Complete` means "there are
/// none"; with `Incomplete` it means "we do not know".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts<T> {
    pub observations: Vec<Observation<T>>,
    pub completeness: Completeness,
}

impl<T> Facts<T> {
    pub fn complete(observations: Vec<Observation<T>>) -> Self {
        Self {
            observations,
            completeness: Completeness::Complete,
        }
    }

    pub fn one(fact: T, provenance: Provenance) -> Self {
        Self::complete(vec![Observation { fact, provenance }])
    }

    pub fn unknown(reason: IncompleteReason) -> Self {
        Self {
            observations: Vec::new(),
            completeness: Completeness::Incomplete(reason),
        }
    }
}

/// Collected facts, one field per [`FactKind`]; `None` = not requested.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct EvidenceSet {
    pub header: Option<Facts<HeaderFact>>,
    pub file_id: Option<Facts<FileIdFact>>,
    pub catalog_metadata: Option<Facts<CatalogMetadataFact>>,
    pub header_comment: Option<Facts<HeaderCommentFact>>,
    pub file_end: Option<Facts<FileEndFact>>,
    pub xref_keywords: Option<Facts<XrefKeywordFact>>,
    pub object_framing: Option<Facts<ObjectFramingFact>>,
    pub object_count: Option<Facts<ObjectCountFact>>,
    pub encryption: Option<Facts<EncryptionFact>>,
    pub file_id_history: Option<Facts<PermanentIdChange>>,
    pub stream_framing: Option<Facts<StreamFramingFact>>,
    pub stream_declarations: Option<Facts<StreamDeclarationFact>>,
    pub content_streams: Option<Facts<ContentStreamFact>>,
    pub undefined_operators: Option<Facts<UndefinedOperatorFact>>,
    pub inline_images: Option<Facts<InlineImageFact>>,
    pub object_syntax: Option<Facts<SyntaxNote>>,
    pub output_intents: Option<Facts<OutputIntentFact>>,
    pub colour_use: Option<Facts<ColourUseFact>>,
    pub annotations: Option<Facts<AnnotationFact>>,
    pub actions: Option<Facts<ActionFact>>,
    pub additional_actions: Option<Facts<AdditionalActionsFact>>,
    pub form_fields: Option<Facts<FormFieldFact>>,
    pub interactive_form: Option<Facts<InteractiveFormFact>>,
    pub file_specifications: Option<Facts<FileSpecFact>>,
    pub embedded_files: Option<Facts<EmbeddedFileFact>>,
    pub optional_content_configs: Option<Facts<OptionalContentConfigFact>>,
    pub catalog_features: Option<Facts<CatalogFeaturesFact>>,
    pub presentation_steps: Option<Facts<PresentationStepsFact>>,
    pub xobjects: Option<Facts<XObjectFact>>,
    pub ext_gstates: Option<Facts<ExtGStateFact>>,
    pub rendering_intents: Option<Facts<RenderingIntentFact>>,
    pub xmp_packets: Option<Facts<XmpPacketFact>>,
    pub fonts: Option<Facts<FontFact>>,
    pub text_shows: Option<Facts<TextShowFact>>,
    pub spot_colours: Option<Facts<SpotColourFact>>,
    pub permissions: Option<Facts<PermissionsFact>>,
    pub signatures: Option<Facts<SignatureFact>>,
    pub page_boxes: Option<Facts<PageBoxFact>>,
    pub structure_names: Option<Facts<StructureNameFact>>,
    pub page_transparency: Option<Facts<PageTransparencyFact>>,
    pub cmyk_overprint: Option<Facts<CmykOverprintFact>>,
    pub inherited_resources: Option<Facts<InheritedResourceFact>>,
    pub glyphs: Option<Facts<GlyphFact>>,
    pub associated_file_marks: Option<Facts<AssociatedFileMarkFact>>,
    pub parse_stop: Option<Facts<ParseStopFact>>,
}

/// Collects facts about one file.
///
/// The file's bytes are always available. The [`Document`] is not when the
/// parser could not account for the whole file; facts that need it are then
/// incomplete with the given reason, while facts from bytes alone (the
/// header) are still collected.
#[derive(Debug)]
pub struct Verifier<'d, 'a> {
    input: &'a [u8],
    document: Result<&'d Document<'a>, IncompleteReason>,
    stop: Option<SyntaxError>,
}

impl<'d, 'a> Verifier<'d, 'a> {
    pub fn new(input: &'a [u8], document: Result<&'d Document<'a>, IncompleteReason>) -> Self {
        Self {
            input,
            document,
            stop: None,
        }
    }

    /// Records the problem that stopped the parse, for files without a
    /// document.
    pub fn stopped_by(mut self, problem: SyntaxError) -> Self {
        self.stop = Some(problem);
        self
    }

    /// The embedded files of every reachable file specification, with
    /// their decoded contents: at most `max_bytes` of contents in total,
    /// a file that would exceed it is reported too large. Not evidence for
    /// any rule; for callers that need the files themselves.
    pub fn embedded_file_contents(
        &self,
        max_bytes: usize,
        budget: &mut WorkBudget,
    ) -> Facts<crate::EmbeddedFileContent> {
        match self.document {
            Ok(document) => crate::attachments::collect(document, max_bytes, budget),
            Err(ref reason) => Facts::unknown(reason.clone()),
        }
    }

    /// Collects exactly the requested facts.
    pub fn collect(&mut self, request: &EvidenceRequest, budget: &mut WorkBudget) -> EvidenceSet {
        use crate::physical::{census, file_end, file_id, framing, header, history, streams, xref};
        let mut set = EvidenceSet::default();
        if request.contains(FactKind::FileHeader) {
            set.header = Some(header::collect(self.input));
        }
        if request.contains(FactKind::ParseStop) {
            set.parse_stop = Some(crate::physical::stop::collect(self.stop.as_ref()));
        }
        if request.contains(FactKind::HeaderComment) {
            set.header_comment = Some(header::collect_comment(self.input));
        }
        let document = self.document.as_ref().map(|d| *d);
        let with = |kind: FactKind| request.contains(kind).then_some(document);
        set.file_id =
            with(FactKind::FileIdentifier).map(|d| on(d, |d| file_id::collect(d, budget)));
        set.catalog_metadata =
            with(FactKind::CatalogMetadata).map(|d| on(d, |d| crate::metadata::collect(d, budget)));
        set.xmp_packets =
            with(FactKind::XmpPackets).map(|d| on(d, |d| crate::xmp::collect(d, budget)));
        set.file_end = with(FactKind::FileEnd).map(|d| on(d, file_end::collect));
        set.xref_keywords = with(FactKind::XrefKeywords).map(|d| on(d, xref::collect));
        set.object_framing =
            with(FactKind::ObjectFraming).map(|d| on(d, |d| framing::collect(d, budget)));
        set.object_count =
            with(FactKind::ObjectCount).map(|d| on(d, |d| census::collect(d, budget)));
        set.encryption = with(FactKind::Encryption).map(|d| on(d, history::collect_encryption));
        set.output_intents = with(FactKind::OutputIntents)
            .map(|d| on(d, |d| crate::colour::output_intents::collect(d, budget)));
        set.file_id_history = with(FactKind::FileIdHistory)
            .map(|d| on(d, |d| history::collect_id_history(d, budget)));
        if request.contains(FactKind::StreamFraming)
            || request.contains(FactKind::StreamDeclarations)
        {
            let (framing, declarations) = match document {
                Ok(document) => {
                    let facts = streams::collect(document, budget);
                    (facts.framing, facts.declarations)
                }
                Err(reason) => (
                    Facts::unknown(reason.clone()),
                    Facts::unknown(reason.clone()),
                ),
            };
            set.stream_framing = request.contains(FactKind::StreamFraming).then_some(framing);
            set.stream_declarations = request
                .contains(FactKind::StreamDeclarations)
                .then_some(declarations);
        }
        if request.contains(FactKind::FileSpecifications)
            || request.contains(FactKind::EmbeddedFiles)
        {
            let facts = match document {
                Ok(document) => crate::files::collect(document, budget),
                Err(reason) => crate::files::FileFacts::unknown(reason),
            };
            set.file_specifications = request
                .contains(FactKind::FileSpecifications)
                .then_some(facts.specs);
            set.embedded_files = request
                .contains(FactKind::EmbeddedFiles)
                .then_some(facts.embedded);
        }
        if [
            FactKind::OptionalContentConfigs,
            FactKind::CatalogFeatures,
            FactKind::PresentationSteps,
        ]
        .into_iter()
        .any(|kind| request.contains(kind))
        {
            let facts = match document {
                Ok(document) => crate::optional_content::collect(document, budget),
                Err(reason) => crate::optional_content::FeatureFacts {
                    configs: Facts::unknown(reason.clone()),
                    catalog: Facts::unknown(reason.clone()),
                    presentation_steps: Facts::unknown(reason.clone()),
                },
            };
            set.optional_content_configs = request
                .contains(FactKind::OptionalContentConfigs)
                .then_some(facts.configs);
            set.catalog_features = request
                .contains(FactKind::CatalogFeatures)
                .then_some(facts.catalog);
            set.presentation_steps = request
                .contains(FactKind::PresentationSteps)
                .then_some(facts.presentation_steps);
        }
        if request.contains(FactKind::PageBoxes) {
            set.page_boxes = Some(on(document, |d| crate::pages::collect(d, budget)));
        }
        if request.contains(FactKind::StructureNames) {
            set.structure_names = Some(on(document, |d| crate::structure::collect(d, budget)));
        }
        if request.contains(FactKind::Permissions) || request.contains(FactKind::Signatures) {
            let facts = match document {
                Ok(document) => crate::signatures::collect(document, budget),
                Err(reason) => crate::signatures::SignatureFacts {
                    permissions: Facts::unknown(reason.clone()),
                    signatures: Facts::unknown(reason.clone()),
                },
            };
            set.permissions = request
                .contains(FactKind::Permissions)
                .then_some(facts.permissions);
            set.signatures = request
                .contains(FactKind::Signatures)
                .then_some(facts.signatures);
        }
        if [
            FactKind::Annotations,
            FactKind::Actions,
            FactKind::AdditionalActions,
            FactKind::FormFields,
            FactKind::InteractiveForm,
        ]
        .into_iter()
        .any(|kind| request.contains(kind))
        {
            let facts = match document {
                Ok(document) => crate::interactive::collect(document, budget),
                Err(reason) => crate::interactive::InteractiveFacts {
                    annotations: Facts::unknown(reason.clone()),
                    actions: Facts::unknown(reason.clone()),
                    additional_actions: Facts::unknown(reason.clone()),
                    form_fields: Facts::unknown(reason.clone()),
                    form: Facts::unknown(reason.clone()),
                },
            };
            set.annotations = request
                .contains(FactKind::Annotations)
                .then_some(facts.annotations);
            set.actions = request.contains(FactKind::Actions).then_some(facts.actions);
            set.additional_actions = request
                .contains(FactKind::AdditionalActions)
                .then_some(facts.additional_actions);
            set.form_fields = request
                .contains(FactKind::FormFields)
                .then_some(facts.form_fields);
            set.interactive_form = request
                .contains(FactKind::InteractiveForm)
                .then_some(facts.form);
        }
        if [
            FactKind::ContentStreams,
            FactKind::UndefinedOperators,
            FactKind::InlineImages,
            FactKind::ObjectSyntax,
            FactKind::ColourUse,
            FactKind::XObjects,
            FactKind::ExtGStates,
            FactKind::RenderingIntents,
            FactKind::Fonts,
            FactKind::TextShows,
            FactKind::SpotColours,
            FactKind::PageTransparency,
            FactKind::CmykOverprint,
            FactKind::InheritedResources,
            FactKind::Glyphs,
            FactKind::AssociatedFileMarks,
        ]
        .into_iter()
        .any(|kind| request.contains(kind))
        {
            let facts = match document {
                Ok(document) => crate::content::collect(document, budget),
                Err(reason) => crate::content::ContentFacts {
                    streams: Facts::unknown(reason.clone()),
                    undefined_operators: Facts::unknown(reason.clone()),
                    inline_images: Facts::unknown(reason.clone()),
                    syntax: Facts::unknown(reason.clone()),
                    colour: Facts::unknown(reason.clone()),
                    spot_colours: Facts::unknown(reason.clone()),
                    xobjects: Facts::unknown(reason.clone()),
                    ext_gstates: Facts::unknown(reason.clone()),
                    intents: Facts::unknown(reason.clone()),
                    fonts: Facts::unknown(reason.clone()),
                    text_shows: Facts::unknown(reason.clone()),
                    page_transparency: Facts::unknown(reason.clone()),
                    cmyk_overprint: Facts::unknown(reason.clone()),
                    inherited_resources: Facts::unknown(reason.clone()),
                    glyphs: Facts::unknown(reason.clone()),
                    associated_file_marks: Facts::unknown(reason.clone()),
                },
            };
            if request.contains(FactKind::ObjectSyntax) {
                let objects = on(document, |d| crate::syntax::collect(d, budget));
                set.object_syntax = Some(merge(objects, facts.syntax));
            }
            set.xobjects = request
                .contains(FactKind::XObjects)
                .then(|| facts.xobjects.clone());
            set.fonts = request
                .contains(FactKind::Fonts)
                .then(|| facts.fonts.clone());
            set.text_shows = request
                .contains(FactKind::TextShows)
                .then(|| facts.text_shows.clone());
            set.inherited_resources = request
                .contains(FactKind::InheritedResources)
                .then(|| facts.inherited_resources.clone());
            set.glyphs = request
                .contains(FactKind::Glyphs)
                .then(|| facts.glyphs.clone());
            set.associated_file_marks = request
                .contains(FactKind::AssociatedFileMarks)
                .then(|| facts.associated_file_marks.clone());
            set.cmyk_overprint = request
                .contains(FactKind::CmykOverprint)
                .then(|| facts.cmyk_overprint.clone());
            set.page_transparency = request
                .contains(FactKind::PageTransparency)
                .then(|| facts.page_transparency.clone());
            set.ext_gstates = request
                .contains(FactKind::ExtGStates)
                .then(|| facts.ext_gstates.clone());
            set.rendering_intents = request
                .contains(FactKind::RenderingIntents)
                .then(|| facts.intents.clone());
            set.spot_colours = request
                .contains(FactKind::SpotColours)
                .then(|| facts.spot_colours.clone());
            set.colour_use = request
                .contains(FactKind::ColourUse)
                .then(|| facts.colour.clone());
            set.content_streams = request
                .contains(FactKind::ContentStreams)
                .then_some(facts.streams);
            set.undefined_operators = request
                .contains(FactKind::UndefinedOperators)
                .then_some(facts.undefined_operators);
            set.inline_images = request
                .contains(FactKind::InlineImages)
                .then_some(facts.inline_images);
        }
        set
    }
}

/// Both families' observations; complete only when both are.
fn merge<T>(mut first: Facts<T>, second: Facts<T>) -> Facts<T> {
    first.observations.extend(second.observations);
    if first.completeness.is_complete() {
        first.completeness = second.completeness;
    }
    first
}

/// Runs `collect` on the document, or reports why there is none.
fn on<'d, 'a, T>(
    document: Result<&'d Document<'a>, &IncompleteReason>,
    collect: impl FnOnce(&'d Document<'a>) -> Facts<T>,
) -> Facts<T> {
    match document {
        Ok(document) => collect(document),
        Err(reason) => Facts::unknown(reason.clone()),
    }
}
