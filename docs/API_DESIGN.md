# StrictPDF API design

**Status:** written 2026-12-14 as a sketch before the code; reviewed
2026-12-15 against `main`. Sections 4 to 8 now show the shape that was
built; rustdoc is the reference for exact signatures. See
[ARCHITECTURE.md](ARCHITECTURE.md) for the layers.

## 1. Design rules for every crate

- Small public surface. Everything is `pub(crate)` until a higher crate needs it.
- Inputs are borrowed bytes (`&'a [u8]`); outputs borrow from them where cheap.
- Problems in the PDF are data (diagnostics, `Completeness`), not `Err`.
- Every output that describes the file carries `Provenance` or a `ByteSpan`.
- Every potentially expensive call takes `&mut WorkBudget`.
- No type from a higher layer appears in a lower layer's signature.
- `#[non_exhaustive]` on public enums and option structs.

## 2. strictpdf-core

```rust
pub struct ObjRef { pub num: u32, pub generation: u16 }
pub struct RevisionId(pub u32);                 // 0 = original, n = nth update
pub struct ByteSpan { pub start: usize, pub end: usize }  // in-memory input

pub struct Provenance {
    pub span: Option<ByteSpan>,                 // in the file
    pub object: Option<ObjRef>,
    pub revision: Option<RevisionId>,
    pub decoded: Option<DecodedSpan>,           // inside a decoded stream
}

#[non_exhaustive]
pub enum Completeness { Complete, Incomplete(IncompleteReason) }

#[non_exhaustive]
pub enum IncompleteReason {
    BudgetExhausted { resource: BudgetKind },
    LimitReached { detail: &'static str },      // a size, count or depth cap
    Unsupported { feature: &'static str },
    Malformed { at: Provenance },
    Unresolvable { reference: ObjRef },
}

pub struct WorkBudget { /* monotonic work + decoded bytes, plus a RetainedBudget */ }
impl WorkBudget {
    pub fn new(limits: Limits) -> Self;
    pub fn charge(&mut self, kind: BudgetKind, amount: u64) -> Result<(), Exhausted>;
    pub fn retain(&self, bytes: usize) -> Result<RetainedCharge, Exhausted>; // released on drop
}
```

## 3. strictpdf-filters

```rust
// One module per filter, no shared Filter enum: the document layer
// (Document::decode) walks a /Filter chain and calls each stage.
// Flate (M1, PR 1):
pub mod flate {
    pub fn decode(encoded: &[u8], predictor: Predictor, limit: usize) -> Result<Vec<u8>, DecodeError>;
    // As decode, plus the work actually done (input read, bytes inflated,
    // bytes a predictor wrote), also on failure: callers charge this, not a
    // worst case.
    pub fn decode_counted(encoded: &[u8], predictor: Predictor, limit: usize)
        -> (Result<Vec<u8>, DecodeError>, usize);
    pub fn max_work_bytes(encoded_len: usize, predictor: Predictor, limit: usize)
        -> Result<usize, DecodeError>;
    // Where a zlib stream followed by other bytes ends (inline images),
    // inflating into scratch only; returns the work done, capped by work_limit.
    pub fn prefix_extent(encoded: &[u8], output_limit: usize, work_limit: usize)
        -> (Result<usize, DecodeError>, usize);
    // Largest output limit whose max_work_bytes fits the remaining budget.
    pub fn output_limit_for_work(encoded_len: usize, predictor: Predictor, work: usize)
        -> Option<usize>;
}
// The same shape for the other general filters (#66, #68):
pub mod lzw { pub fn decode_counted(encoded: &[u8], params: LzwParams, limit: usize)
                  -> (Result<Vec<u8>, DecodeError>, usize);
              pub fn prefix_extent(/* … */); }      // inline image data end
pub mod ascii_hex { pub fn decode_counted(..); pub fn data_end(data: &[u8]) -> Result<usize, DecodeError>; }
pub mod ascii85   { pub fn decode_counted(..); pub fn data_end(..); }
pub mod run_length { pub fn decode_counted(..); pub fn prefix_extent(..); }
// Image filters are not decoded; only where inline JPEG data ends:
pub mod dct { pub fn data_end(data: &[u8]) -> (Result<usize, DecodeError>, usize); }

pub fn reverse_predictor(data: Vec<u8>, predictor: Predictor, limit: usize)
    -> Result<Vec<u8>, DecodeError>;
```

`DecodeError` distinguishes corrupt data, unsupported parameters and budget
exhaustion. Building the parameters (`Predictor`, `LzwParams`) from a PDF
dictionary is the parser's job, so this crate never sees PDF objects.

## 4. strictpdf-parser

The sketch had one `parse_file` returning a partial `FileStructure` with
diagnostics. What was built is stricter: the whole-file inventory either
accounts for every byte or stops at the first structural problem.

```rust
/// Every byte of the file assigned to a region; Err at the first problem.
/// Charges the run's WorkBudget for every section, object and gap read and
/// every stream decoded; running out is SyntaxErrorKind::BudgetExhausted.
pub fn build_inventory(input: &[u8], limits: StructureLimits, budget: &mut WorkBudget)
    -> Result<Inventory, SyntaxError>;
pub fn parse_revisions(input: &[u8], limits: StructureLimits, budget: &mut WorkBudget)
    -> Result<Vec<Revision>, SyntaxError>;

pub struct Inventory {
    pub header: Header,
    pub revisions: Vec<Revision>,               // oldest first
    pub regions: Vec<Region>,                   // file order, no gaps or overlaps
    pub objects: Vec<PhysicalObject>,           // file order
    pub compressed: Vec<CompressedMember>,      // object-stream members
    pub linearization: Option<Linearization>,   // dictionary and /L; hint tables not read
    /* per-revision entry index */
}
impl Inventory {
    pub fn entry_as_of(&self, revision: usize, object: u32) -> Option<(usize, &XrefEntry)>;
    pub fn parse_object(&self, input: &[u8], object: &PhysicalObject, /* … */) -> /* … */;
}

pub struct Revision {
    pub index: usize, pub span: ByteSpan,
    pub section: Section, pub footer: Footer,
    pub companion: Option<XrefStream>,          // /XRefStm of a hybrid section
    pub prev: Option<usize>,
    pub main: Option<Box<MainSection>>,         // linearized: first-page + main = one revision
}

pub struct SyntaxError { pub kind: SyntaxErrorKind, pub offset: usize, pub detail: &'static str, /* … */ }
impl SyntaxError { pub fn is_inconclusive(&self) -> bool; }  // unsupported, not malformed

pub struct Value { pub span: ByteSpan, pub kind: ValueKind }
pub enum ValueKind { Null, Boolean(bool), Integer(Number), Real(Number), Name(Vec<u8>),
                     String(PdfString), Array(Vec<Value>), Dictionary(Dictionary), Reference(ObjRef) }
pub struct Number { /* source text */ }     // limits are checked on the spelling

pub mod content {
    /// Content-stream tokenizer: operations with spans and inline image headers.
    pub struct ContentParser<'a> { /* … */ }
}
```

Building blocks are public too: `parse_header`, `parse_indirect_object`,
`parse_xref_section`, `parse_xref_stream`, `parse_object_stream`, the lexer
and `Parser`. The parser does not follow references, except a stream's
indirect `/Length`.

## 5. strictpdf-document

Implemented: opening, effective xref, resolution, effective trailer,
Catalog (PR #8), stream access (PR #10), page tree, inherited attributes and
page boxes (PR #11), resources, effective version and extensions (PR #12).

```rust
pub enum RevisionPolicy { Latest, Exact(RevisionId) }

pub struct Document<'a> { /* borrows input + parser Inventory */ }

impl<'a> Document<'a> {
    /// Err only for caller mistakes (unknown revision, foreign input).
    pub fn open(input: &'a [u8], inventory: &'a Inventory,
                policy: RevisionPolicy, options: OpenOptions) -> Result<Self, OpenError>;

    pub fn revision(&self) -> RevisionId;
    pub fn header(&self) -> &Header;
    pub fn trailer(&self) -> &EffectiveTrailer;   // Size, Root, Info, ID, Encrypt + source revision
    pub fn is_encrypted(&self) -> bool;

    pub fn entry(&self, object: u32) -> Option<EffectiveEntry>;
    pub fn check_free_list(&self, budget: &mut WorkBudget) -> FreeListCheck;

    pub fn resolve(&self, r: ObjRef, budget: &mut WorkBudget) -> Resolution;
    pub fn deref<'v>(&self, v: &'v Value, budget: &mut WorkBudget) -> Deref<'v>;
    pub fn field<'v>(&self, d: &'v Dictionary, key: &[u8], budget: &mut WorkBudget) -> Field<'v>;

    pub fn catalog(&self, budget: &mut WorkBudget) -> Result<Catalog, CatalogError>;

    // Streams (PR #10)
    pub fn stream(&self, object: &Arc<ResolvedObject>, budget: &mut WorkBudget) -> Option<StreamAccess>;
    pub fn raw(&self, access: &StreamAccess) -> &'a [u8];
    pub fn decode(&self, access: &StreamAccess, budget: &mut WorkBudget) -> Decoded<'a>;
    pub fn stream_objects(&self, budget: &mut WorkBudget) -> Result<Vec<ObjRef>, IncompleteReason>;
    // Pages (PR #11)
    pub fn page_tree(&self, limits: PageTreeLimits, budget: &mut WorkBudget) -> PageTree;
    pub fn page_attribute<'t>(&self, tree: &'t PageTree, page: usize, a: Inheritable,
                              budget: &mut WorkBudget) -> AttributeLookup<'t>;
    pub fn page_box(&self, tree: &PageTree, page: usize, kind: PageBox,
                    budget: &mut WorkBudget) -> BoxValue;
    // Resources (PR #12): three steps so every borrow has an owner
    pub fn resources<'v>(&self, value: &'v ValueRef<'_>, container: ObjectOrigin)
                         -> Result<Resources<'v>, ResourcesError>;
    pub fn resource_category<'v>(&self, r: &Resources<'v>, c: ResourceCategory,
                                 budget: &mut WorkBudget) -> CategoryLookup<'v>;
    pub fn resource_entries<'c>(&self, c: &'c CategoryValue<'_>,
                                budget: &mut WorkBudget) -> CategoryEntries<'c>;
    // Version and extensions (PR #12)
    pub fn version(&self, catalog: &Catalog, budget: &mut WorkBudget) -> EffectiveVersion;
    pub fn extensions(&self, catalog: &Catalog, budget: &mut WorkBudget) -> Extensions;
}

pub enum CategoryEntries<'c> {
    Named(Vec<ResourceEntry<'c>>),               // kind(), problem(): WrongType, DuplicateName,
                                                 // Discriminator, StreamMismatch
    ProcSet(Vec<ProcSetItem<'c>>), WrongContainer { found, provenance }, Incomplete(..),
}
pub struct EffectiveVersion { pub header: PdfVersion, pub catalog: CatalogVersion }
//   effective(): later of the two; None when /Version is present but unreadable

pub enum Resolution {
    Object(Arc<ResolvedObject>),                // body + stream bounds + ObjectOrigin
    Free { entry_revision }, Missing, GenerationMismatch { found, entry_revision },
    Incomplete(IncompleteReason),
}

pub enum Deref<'v> { Value(ValueRef<'v>), Null(NullCause), Incomplete(IncompleteReason) }
pub enum NullCause { Explicit, Free { .. }, Missing { .. }, GenerationMismatch { .. } }

pub struct ObjectOrigin { pub id, pub selected, pub entry_revision, pub location: Location }
pub enum Location {
    File { span, revision },
    Compressed { container, container_span, container_revision, index, decoded },
}

pub struct StreamAccess { pub object, pub data: ByteSpan, pub filters: FilterChain }
pub enum FilterChain { Declared(Vec<DeclaredFilter>), Malformed { detail, at }, Incomplete(..) }
pub enum Decoded<'a> {
    Data(DecodedStream<'a>),                    // Cow: borrowed when unfiltered
    Unsupported { feature }, Invalid { detail, at }, Incomplete(IncompleteReason),
}

pub struct PageTree {
    pub nodes: Vec<PageNode>, pub pages: Vec<usize>,    // pages index into nodes
    pub problems: Vec<PageTreeProblem>,                 // Count, Parent, Kids, types, revisits
    pub completeness: Completeness,                     // Incomplete if a subtree was skipped
}
```

`null`, and references to free, missing or wrong-generation objects, all
read as "no value" (`Deref::Null`), keeping the cause (ISO 32000-1 §7.3.10).
Value spans are file offsets for `Location::File` and decoded offsets for
`Location::Compressed`; `ObjectOrigin::provenance_of` labels them correctly.
Unlike 0.8, objects compressed in a later revision resolve.

`Document` holds no font cache, content-interpreter limits or other
higher-layer state. Those live in verification. Its only cache is decoded
object streams, held against the retained budget.

## 6. strictpdf-verification

Implemented: `FileHeader`, `FileIdentifier` and
`CatalogMetadata` facts (PR #9); physical and history facts `HeaderComment`,
`FileEnd`, `XrefKeywords`, `ObjectFraming`, `ObjectCount`, `Encryption` and
`FileIdHistory` (PR #13); `StreamFraming` and `StreamDeclarations` for every
stream in the file (PR #14, using `Document::read_physical`);
`ContentStreams`, `UndefinedOperators` and `InlineImages` (PR #15), collected
together in one pass over every content stream reachable from the pages
(`content::discovery` finds the streams with their resources, `content::scan`
tokenizes each once with the parser's `ContentParser`). `ObjectSyntax` (PR #16) merges a census of every
object and trailer value with the operands the content scan sees. `OutputIntents` (PR #17) reads the
Catalog's output intents and the ICC headers of their profiles. `ColourUse` (PR #18) comes from the same content
scan: the device and ICC-based colour spaces content puts to use. `Annotations`, `Actions`,
`AdditionalActions`, `FormFields` and `InteractiveForm` (PR #19) come from one walk of the Catalog
(OpenAction, AA, Outlines, AcroForm field tree) and every page's `/AA` and `/Annots`. `FileSpecifications` and
`EmbeddedFiles` (PR #20) come from a walk of every object reachable from the trailer;
`OptionalContentConfigs`, `CatalogFeatures` and `PresentationSteps` from the Catalog and pages. `XObjects`, `ExtGStates` and `RenderingIntents` (PR #21) come with the content facts, from every reached resource dictionary and the `ri` operator. `XmpPackets` (PR #22) reads every metadata stream with our own XML reader into an XMP property tree (`XmpNode`). `Fonts` (PR #25) comes with the content facts too: every font dictionary of a reachable resource dictionary and each Type 0 descendant, with CMaps and embedded programs (PRs #26 to #29, #41 to #44). `TextShows` (PR #30), `Halftones` within `ExtGStates` (PR #31), `SpotColours` (PR #32), `Signatures` and `Permissions` (PR #33), `PageBoxes` (PR #34), JPX headers in `XObjects` (PR #35), `StructureNames` (PR #36), `PageTransparency` (PR #38), `CmykOverprint` (PR #39), `InheritedResources` (PR #40), `Glyphs` (PRs #42 to #44) and `ParseStop` (PR #48) complete the set the 146 rules need. Facts about the file as a whole (every revision's
xref tables and objects) are read from the parser's inventory; facts about
the document use the selected revision, and history facts open earlier
revisions with `Document::at_revision`. `Verifier::new(input, document)` takes the
document as a `Result`, so facts from bytes alone (the header) are still
collected when the parser could not account for the whole file.

The engine collects facts on request.

```rust
pub struct EvidenceRequest { /* bit set of FactKind */ }

#[non_exhaustive]
pub enum FactKind {   // one per fact family named above, e.g.
    FileHeader, FileIdentifier, StreamFraming, ContentStreams, ColourUse,
    OutputIntents, Fonts, Glyphs, XmpPackets, Annotations, Signatures, ParseStop, /* … */
}

pub struct Verifier<'d, 'a> { /* input, document or why there is none, caches */ }

impl<'d, 'a> Verifier<'d, 'a> {
    pub fn new(input: &'a [u8], document: Result<&'d Document<'a>, IncompleteReason>) -> Self;
    /// The structural problem the parser stopped at, as a ParseStop fact.
    pub fn stopped_by(self, problem: SyntaxError) -> Self;
    pub fn collect(&mut self, request: &EvidenceRequest, budget: &mut WorkBudget)
        -> EvidenceSet;
}

pub struct Observation<T> { pub fact: T, pub provenance: Provenance }

pub struct Facts<T> {
    pub observations: Vec<Observation<T>>,
    pub completeness: Completeness,             // did we see everything?
}

pub struct EvidenceSet {
    pub header: Option<Facts<HeaderFact>>,      // None = not requested
    pub fonts: Option<Facts<FontFact>>,
    pub colour_use: Option<Facts<ColourUseFact>>,
    // …one field per FactKind
}
```

Hard rule: no type here contains "pass", "fail", "violation" or a PDF/A clause
number. A fact is something like `ColourFact::DeviceColourUsed { space, context }`
or a `FontFact` whose embedded program is absent.

`Facts::completeness` is what lets a rule say `Indeterminate` honestly: an
empty observation list with `Incomplete` means "we don't know", with
`Complete` it means "there are none".

## 7. strictpdf-pdfa

```rust
pub struct RuleId(pub &'static str);            // veraPDF id, e.g. "R-6.2.4.3-2"
pub struct Clause(pub &'static str);            // ISO 19005-3 clause

pub trait Rule: Sync {
    fn id(&self) -> RuleId;
    fn clause(&self) -> Clause;
    fn description(&self) -> &'static str;
    fn requires(&self) -> EvidenceRequest;
    fn supplementary(&self) -> bool { false }   // outside the profile, not counted
    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome;
}

#[non_exhaustive]
pub enum RuleOutcome {
    Passed,
    Failed(Vec<Violation>),                     // each with Provenance
    Indeterminate(IncompleteReason),
    NotApplicable,
    Unsupported,
}

pub struct Profile { /* ordered list of &'static dyn Rule, total_rules */ }
impl Profile {
    pub fn pdfa3b() -> &'static Profile;        // 146 of 146 rules
    pub fn is_complete(&self) -> bool;
}

pub fn evaluate(profile: &Profile, verifier: &mut Verifier, parsing: &Completeness,
                budget: &mut WorkBudget) -> ConformanceReport;
```

**Status aggregation** (carried over unchanged from 0.8.x):

- any `Failed` → `NonCompliant` (a confirmed violation is never lost)
- else, parsing `Complete` *and* every rule `Passed` or `NotApplicable` and
  the profile fully implemented (true for PDF/A-3b since #42) → `Compliant`
- else → `Indeterminate`

## 8. strictpdf (facade)

Reviewed for 1.0 on 2026-12-15. The facade owns every type it exposes and
re-exports nothing from the inner crates, so they can stay 0.x and change
freely while this API is stable. Validation never returns `Err`: problems in
the file are in the report.

```rust
pub fn validate_pdfa3b(bytes: &[u8]) -> ValidationReport;

pub struct Validator { /* profile, limits */ }
impl Validator {
    pub fn pdfa3b() -> Self;
    pub fn with_limits(self, limits: Limits) -> Self;
    pub fn with_associated_files(self, enabled: bool) -> Self;   // 1.1, off by default
    pub fn validate(&self, bytes: &[u8]) -> ValidationReport;
}

pub struct Limits {
    pub work: u64, pub decoded_bytes: u64, pub retained_bytes: usize,   // run budgets
    pub object_bytes: usize,                    // largest object, stream data included
    pub xref_entries: usize,                    // all revisions together
    pub revisions: usize,
    pub page_tree_nodes: usize,
    pub associated_file_bytes: usize,           // 1.1: cap on returned file data
}
//   Default, unlimited(), and a with_*() builder per field

pub enum ValidationStatus { Compliant, NonCompliant, Indeterminate }

pub struct ValidationReport {
    pub profile: String,                        // "PDF/A-3b"
    pub status: ValidationStatus,
    pub parsing: Option<Reason>,                // why the file was not read completely
    pub findings: Vec<Finding>,                 // one per violation
    pub rules: Vec<RuleSummary>,                // every rule: outcome and reason
    pub coverage: Coverage,                     // profile rules only, the counts add up
    pub associated_files: Option<AssociatedFiles>, // 1.1, only when asked for
}

pub struct AssociatedFiles {                    // 1.1
    pub files: Vec<AssociatedFile>,             // one per embedded file stream of a file spec
    pub factur_x: Option<FacturX>,              // fx: XMP properties of the Catalog's packet
    pub incomplete: Option<Reason>,             // the list may be missing files
}
//   factur_x_xml() -> Option<&AssociatedFile>

pub struct AssociatedFile {
    pub file_spec: Option<ObjRef>, pub stream: ObjRef,
    pub file_name: Option<String>, pub unicode_file_name: Option<String>,   // /F, /UF
    pub description: Option<String>, pub mime_type: Option<String>,
    pub relationship: Option<String>,           // /AFRelationship
    pub associated: bool,                       // some /AF refers to it
    pub associated_with_document: bool,         // the Catalog's /AF does
    pub in_embedded_files: bool,
    pub params: FileParams,                     // /Size, dates, /CheckSum as stored
    pub contents: FileContents,                 // Data(bytes) | TooLarge { size } | Unavailable(Reason)
}

pub struct Finding {
    pub rule_id: String,
    pub clause: String,
    pub description: String,                    // what the rule requires
    pub message: String,                        // what this file has
    pub location: Option<Location>,
}

pub struct RuleSummary {
    pub rule_id: String, pub clause: String, pub outcome: RuleOutcome,
    pub reason: Option<Reason>,                 // when Indeterminate
    pub supplementary: bool,                    // a check outside the profile
}

pub enum Reason {
    LimitReached { resource: Resource },        // Work, DecodedBytes, RetainedBytes
    StructureLimit { detail: String },          // one of the structure caps
    Unsupported { feature: String },
    Malformed { location: Location, detail: String },
    Unresolvable { object: ObjRef },
}

pub struct Location {
    pub object: Option<ObjRef>, pub span: Option<ByteSpan>,
    pub decoded: Option<DecodedSpan>,           // stream + span in its decoded data
}
```

The structure caps map onto `StructureLimits` and `PageTreeLimits`; the
parser's other caps (token, string and dictionary sizes, xref section
sizes) stay at their defaults and are not exposed, nor is nesting depth,
which a hard limit of 128 bounds anyway.

`ValidationStatus`, `RuleOutcome`, `Reason`, `Location`, `Finding` and
`ObjRef` implement `Display`. All public enums and structs with public
fields are `#[non_exhaustive]`, so variants and fields can be added after
1.0; a page number in `Location` is one such later addition.

Compared with 0.8.192 the function name, the three-state status and
`is_compliant()` stay. `Severity` is gone (every finding was an error).
`object_reference: Option<String>` became a typed `Location`, and `rules`,
`coverage` and `parsing` are new. Rule ids changed from `pdfcraft.pdfa.*`
to the profile's own ids. Exact 0.8 compatibility was not kept: the old
public route was PdfCraft-backed and never returned `Compliant`.

Associated files (1.1) are read after the rules, with the run's remaining
budget, so asking for them cannot make a rule indeterminate. The
verification layer finds the file specifications with the same walk the
rules use, reading the extra entries (`/Desc`, `/Params` values, the Catalog's
`/AF`) only in this mode, and decodes each embedded stream through the
document's bounded decoders. Unfiltered data over the cap is not decoded.
Text strings are decoded from UTF-16BE, UTF-8 (with BOM) or PDFDocEncoding.

## 9. Decided while building, and still open

- Numbers keep their source text (`Number`); limits are compared on the
  spelling, never through `f64`.
- `EvidenceSet` is a struct of options, one per `FactKind`.
- Async/streaming input: not planned; whole-file `&[u8]` only.
- Still open: a CLI binary (`strictpdf-cli`). The harnesses in `tools/`
  call the crates directly instead.
