//! Profiles: ordered rule lists.

use crate::Rule;
use crate::rules::{
    actions, annotations, colour, content, features, file_structure, files, fonts, forms, graphics,
    metadata, objects, optional_content, signatures, streams, supplementary, syntax,
    xmp_properties, xmp_schemas,
};

/// An ordered set of rules and how much of the normative profile they cover.
pub struct Profile {
    pub name: &'static str,
    rules: &'static [&'static dyn Rule],
    /// Rules in the normative profile, implemented or not.
    pub total_rules: usize,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Profile")
            .field("name", &self.name)
            .field("implemented", &self.implemented())
            .field("total_rules", &self.total_rules)
            .finish()
    }
}

static PDFA3B_RULES: &[&dyn Rule] = &[
    &file_structure::HeaderVersion,
    &file_structure::BinaryComment,
    &file_structure::FileIdentifier,
    &file_structure::NotEncrypted,
    &file_structure::NothingAfterEof,
    &file_structure::XrefKeywordEol,
    &syntax::EvenHexStrings,
    &syntax::HexDigitsOnly,
    &streams::StreamLength,
    &streams::StreamKeywords,
    &streams::NoExternalStreams,
    &streams::StreamFilters,
    &syntax::UnicodeNames,
    &objects::ObjectSpacing,
    &content::InlineImageFilters,
    &signatures::PermissionKeys,
    &signatures::SignatureReferenceDigests,
    &syntax::IntegerLimit,
    &syntax::RealMaximum,
    &syntax::StringLength,
    &syntax::NameLength,
    &syntax::RealMinimum,
    &objects::IndirectObjectCount,
    &content::GraphicsStateNesting,
    &colour::DeviceNComponentLimit,
    &fonts::CMapMaximalCid,
    &syntax::PageBoundarySize,
    &content::DefinedOperators,
    &content::ExplicitResources,
    &colour::OutputProfileHeader,
    &colour::SharedOutputProfile,
    &colour::NoPdfxProfileRef,
    &colour::InputProfileHeader,
    &colour::CmykOverprintMode,
    &colour::DeviceRgb,
    &colour::DeviceCmyk,
    &colour::DeviceGray,
    &colour::DeviceNColorants,
    &colour::SeparationConsistency,
    &graphics::NoTransfer,
    &graphics::Transfer2Default,
    &graphics::NoHalftonePhase,
    &graphics::HalftoneTypes,
    &graphics::NoHalftoneName,
    &graphics::HalftoneTransferFunctions,
    &graphics::RenderingIntents,
    &graphics::NoImageAlternates,
    &graphics::NoImageOpi,
    &graphics::NoImageInterpolate,
    &graphics::ImageBitDepth,
    &graphics::MaskBitDepth,
    &graphics::JpxChannels,
    &graphics::JpxColourSpecifications,
    &graphics::JpxColourMethod,
    &graphics::JpxNoCieJab,
    &graphics::JpxBitDepth,
    &graphics::NoFormPostScript,
    &graphics::NoReferenceXObjects,
    &graphics::NoPostScriptXObjects,
    &graphics::BlendModes,
    &colour::PageGroupColourSpace,
    &fonts::FontType,
    &fonts::FontSubtype,
    &fonts::FontBaseFont,
    &fonts::FontFirstChar,
    &fonts::FontLastChar,
    &fonts::FontWidths,
    &fonts::FontFileSubtype,
    &fonts::Type0CharacterCollection,
    &fonts::CidFontType2CidToGidMap,
    &fonts::Type0CMap,
    &fonts::CMapWMode,
    &fonts::CMapReferences,
    &fonts::FontsEmbedded,
    &fonts::GlyphsPresent,
    &fonts::Type1CharSet,
    &fonts::CidFontCidSet,
    &fonts::GlyphWidths,
    &fonts::NonSymbolicTrueTypeCmap,
    &fonts::NonSymbolicTrueTypeEncoding,
    &fonts::SymbolicTrueTypeEncoding,
    &fonts::SymbolicTrueTypeCmap,
    &fonts::NoNotdefGlyphs,
    &annotations::PermittedSubtype,
    &annotations::FlagsPresent,
    &annotations::FlagValues,
    &annotations::AppearancePresent,
    &annotations::NormalAppearanceOnly,
    &annotations::ButtonAppearanceStates,
    &annotations::NormalAppearanceStream,
    &forms::WidgetActions,
    &forms::FieldAdditionalActions,
    &forms::NoNeedAppearances,
    &forms::NoXfa,
    &forms::NoNeedsRendering,
    &signatures::ByteRangeCoversFile,
    &signatures::SigningCertificate,
    &signatures::SingleSigner,
    &actions::PermittedActions,
    &actions::PermittedNamedActions,
    &actions::NoCatalogAdditionalActions,
    &actions::NoPageAdditionalActions,
    &metadata::CatalogMetadataPresent,
    &metadata::PacketBytes,
    &metadata::PacketEncodingAttribute,
    &metadata::PacketSerialization,
    &metadata::PacketUtf8,
    &metadata::HasIdentification,
    &metadata::IdentificationPart,
    &metadata::IdentificationConformance,
    &metadata::PartPrefix,
    &metadata::ConformancePrefix,
    &metadata::AmendmentPrefix,
    &metadata::CorrigendumPrefix,
    &xmp_properties::PropertyDefined,
    &xmp_properties::PropertyValueTypeCorrect,
    &xmp_schemas::NoUndefinedFields,
    &xmp_schemas::SchemasContainer,
    &xmp_schemas::SchemaName,
    &xmp_schemas::SchemaNamespace,
    &xmp_schemas::SchemaPrefix,
    &xmp_schemas::SchemaProperties,
    &xmp_schemas::SchemaValueTypes,
    &xmp_schemas::PropertyName,
    &xmp_schemas::PropertyValueType,
    &xmp_schemas::PropertyCategory,
    &xmp_schemas::PropertyDescription,
    &xmp_schemas::ValueTypeName,
    &xmp_schemas::ValueTypeNamespace,
    &xmp_schemas::ValueTypePrefix,
    &xmp_schemas::ValueTypeDescription,
    &xmp_schemas::ValueTypeFields,
    &xmp_schemas::FieldName,
    &xmp_schemas::FieldValueType,
    &xmp_schemas::FieldDescription,
    &files::EmbeddedFileMimeType,
    &files::FileNames,
    &files::Relationship,
    &files::Associated,
    &optional_content::ConfigName,
    &optional_content::UniqueConfigName,
    &optional_content::OrderListsGroups,
    &optional_content::NoAutoState,
    &features::NoAlternatePresentations,
    &features::NoPresentationSteps,
    &features::NoRequirements,
    &supplementary::PermanentFileIdentifier,
    &supplementary::JpxIccProfile,
    &supplementary::EmbeddedFileModDate,
    &supplementary::AssociatedFileMarkedPoints,
    &supplementary::RevocationSignedAttribute,
    &supplementary::EmbeddableFontProgram,
    &supplementary::TrueTypeStandardMapping,
];

static PDFA3B: Profile = Profile {
    name: "PDF/A-3b",
    rules: PDFA3B_RULES,
    // Unique rule ids in the pinned veraPDF PDFA-3B.xml (fc5a92f2).
    total_rules: 146,
};

impl Profile {
    /// ISO 19005-3 conformance level B, all 146 rules of the pinned profile
    /// (see [`Profile::is_complete`]).
    pub fn pdfa3b() -> &'static Self {
        &PDFA3B
    }

    /// Profile rules and supplementary checks, in evaluation order.
    pub fn rules(&self) -> &'static [&'static dyn Rule] {
        self.rules
    }

    /// Implemented rules of the normative profile (supplementary checks
    /// not counted).
    pub fn implemented(&self) -> usize {
        self.rules.iter().filter(|r| !r.supplementary()).count()
    }

    /// True when every rule of the normative profile is implemented. Only
    /// then can a file be found compliant.
    pub fn is_complete(&self) -> bool {
        self.implemented() >= self.total_rules
    }
}
