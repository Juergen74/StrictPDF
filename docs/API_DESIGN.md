# StrictPDF API design

**Status:** draft, 2026-12-14. Signatures are sketches to fix the *shape* of
each boundary; names and details will move while the parser crate is built.
See [ARCHITECTURE.md](ARCHITECTURE.md) for the layers.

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
pub enum Filter { Flate, AsciiHex, Ascii85, Lzw, RunLength /* … */ }
pub struct DecodeParams { pub predictor: Predictor, /* EarlyChange, … */ }

// Implemented (M1, PR 1):
pub mod flate {
    pub fn decode(encoded: &[u8], predictor: Predictor, limit: usize) -> Result<Vec<u8>, DecodeError>;
    pub fn estimated_work_bytes(encoded_len: usize, predictor: Predictor, limit: usize)
        -> Result<usize, DecodeError>;   // charge this before decoding
}
pub fn reverse_predictor(data: Vec<u8>, predictor: Predictor, limit: usize)
    -> Result<Vec<u8>, DecodeError>;
```

`DecodeError` distinguishes corrupt data, unsupported parameters and budget
exhaustion. Building `DecodeParams` from a PDF dictionary is the parser's job,
so this crate never sees PDF objects.

## 4. strictpdf-parser

```rust
pub struct ParseOptions { pub limits: Limits }

/// Whole-file physical parse: header, revisions, xref sections, inventory.
pub fn parse_file<'a>(
    bytes: &'a [u8],
    options: &ParseOptions,
    budget: &mut WorkBudget,
) -> FileStructure<'a>;

pub struct FileStructure<'a> {
    pub header: Option<Header>,
    pub revisions: Vec<PhysicalRevision>,       // oldest first
    pub inventory: ObjectInventory,             // object spans, compressed members
    pub linearization: Option<Linearization>,
    pub diagnostics: Vec<SyntaxDiagnostic>,
    pub completeness: Completeness,
    bytes: &'a [u8],
}

impl<'a> FileStructure<'a> {
    /// Parse the indirect object at a known location.
    pub fn object_at(&self, location: ObjectLocation, budget: &mut WorkBudget)
        -> Result<IndirectObject<'a>, SyntaxDiagnostic>;
}

pub struct Located<T> { pub value: T, pub span: ByteSpan }

pub enum Object<'a> {
    Null, Bool(bool), Integer(i64), Real(Real),
    Name(Name<'a>), String(PdfString<'a>),
    Array(Vec<Located<Object<'a>>>),
    Dict(Dict<'a>),
    Ref(ObjRef),
}

pub struct IndirectObject<'a> {
    pub id: ObjRef,
    pub body: Located<Object<'a>>,
    pub stream: Option<StreamData<'a>>,         // dict + raw data span, undecoded
}

pub mod content {
    /// Tokenizer for content streams: operands and operators with spans.
    pub fn tokens<'a>(data: &'a [u8]) -> ContentTokens<'a>;
}
```

The parser does not follow references. `Real` keeps its source text so that
precision and implementation-limit checks can be exact later.

## 5. strictpdf-document

Implemented so far: opening, effective xref, resolution, effective trailer,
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

Implemented so far: `FileHeader`, `FileIdentifier` and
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
`OptionalContentConfigs`, `CatalogFeatures` and `PresentationSteps` from the Catalog and pages. `XObjects`, `ExtGStates` and `RenderingIntents` (PR #21) come with the content facts, from every reached resource dictionary and the `ri` operator. `XmpPackets` (PR #22) reads every metadata stream with our own XML reader into an XMP property tree (`XmpNode`). `Fonts` (PR #25) comes with the content facts too: every font dictionary of a reachable resource dictionary and each Type 0 descendant. Facts about the file as a whole (every revision's
xref tables and objects) are read from the parser's inventory; facts about
the document use the selected revision, and history facts open earlier
revisions with `Document::at_revision`. `Verifier::new(input, document)` takes the
document as a `Result`, so facts from bytes alone (the header) are still
collected when the parser could not account for the whole file.

The engine collects facts on request.

```rust
pub struct EvidenceRequest { /* bit set of FactKind */ }

#[non_exhaustive]
pub enum FactKind {
    PhysicalStructure, StreamDeclarations, ObjectLimits,
    Metadata, MetadataHistory, OutputIntents,
    PageContent, ColourUsage, Transparency, Fonts, Images,
    Annotations, Actions, Forms, Signatures, Permissions, EmbeddedFiles,
}

pub struct Verifier<'d, 'a> { /* document + caches */ }

impl<'d, 'a> Verifier<'d, 'a> {
    pub fn new(document: &'d Document<'a>) -> Self;
    pub fn collect(&mut self, request: &EvidenceRequest, budget: &mut WorkBudget)
        -> EvidenceSet;
}

pub struct Observation<T> { pub fact: T, pub provenance: Provenance }

pub struct Facts<T> {
    pub observations: Vec<Observation<T>>,
    pub completeness: Completeness,             // did we see everything?
}

pub struct EvidenceSet {
    pub fonts: Option<Facts<FontFact>>,         // None = not requested
    pub colour: Option<Facts<ColourFact>>,
    pub metadata: Option<Facts<MetadataFact>>,
    // …one field per FactKind
}
```

Hard rule: no type here contains "pass", "fail", "violation" or a PDF/A clause
number. A fact is something like `ColourFact::DeviceColourUsed { space, context }`
or `FontFact::ProgramNotEmbedded { font }`.

`Facts::completeness` is what lets a rule say `Indeterminate` honestly: an
empty observation list with `Incomplete` means "we don't know", with
`Complete` it means "there are none".

## 7. strictpdf-pdfa

```rust
pub struct RuleId(&'static str);                // e.g. "6.2.4.3-2"
pub struct Clause(&'static str);                // ISO 19005-3 clause

pub trait Rule: Sync {
    fn id(&self) -> RuleId;
    fn clause(&self) -> Clause;
    fn requires(&self) -> EvidenceRequest;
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

pub struct Profile { /* ordered list of &'static dyn Rule */ }
impl Profile { pub fn pdfa3b() -> &'static Profile; }

pub fn evaluate(profile: &Profile, verifier: &mut Verifier, budget: &mut WorkBudget)
    -> ConformanceReport;
```

**Status aggregation** (carried over unchanged from 0.8.x):

- any `Failed` → `NonCompliant` (a confirmed violation is never lost)
- else, parsing `Complete` *and* every applicable rule `Passed` and the
  profile fully implemented → `Compliant`
- else → `Indeterminate`

## 8. strictpdf (facade)

```rust
pub fn validate_pdfa3b(bytes: &[u8]) -> ValidationReport;

pub struct Validator { /* profile, limits */ }
impl Validator {
    pub fn pdfa3b() -> Self;
    pub fn with_limits(self, limits: Limits) -> Self;
    pub fn validate(&self, bytes: &[u8]) -> ValidationReport;
}

pub enum ValidationStatus { Compliant, NonCompliant, Indeterminate }
pub enum Severity { Error, Warning, Information }

pub struct ValidationReport {
    pub status: ValidationStatus,
    pub findings: Vec<Finding>,
    pub coverage: Coverage,                     // rules passed/failed/indeterminate/unsupported
}

pub struct Finding {
    pub rule_id: String,
    pub clause: Option<String>,
    pub description: String,
    pub severity: Severity,
    pub location: Option<Location>,             // typed, replaces object_reference: Option<String>
}

pub struct Location { pub object: Option<ObjRef>, pub span: Option<ByteSpan>, pub page: Option<usize> }
```

Compared with 0.8.192 the function name, the three-state status, `Severity`
and `is_compliant()` stay. `object_reference: Option<String>` becomes a typed
`Location`, and `coverage` is new. Rule ids change from `pdfcraft.pdfa.*` to
the profile's own ids. Since the old public route was PdfCraft-backed and never
returned `Compliant`, I recommend not preserving exact 0.8 compatibility.

## 9. Not decided yet

- Whether `Real` is a decimal type or `f64` plus source text.
- Whether `EvidenceSet` is a struct of options (above) or a type-map.
- Async/streaming input: not planned; whole-file `&[u8]` only.
- A CLI binary (`strictpdf-cli`): useful for the corpus harness, can come
  with the vertical slice.
