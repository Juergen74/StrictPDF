# Capability ledger: 0.8.192 → rewrite

**Status:** started 2026-12-14. Lists every capability of `StrictPDF-reference`
(0.8.192, commit `881f475`) and where it stands in the rewrite. Update the row
in the same PR that changes its state.

States:

- **ported**: behaviour carried over closely, tests ported with it;
- **rewritten**: same capability, new design (say what changed in Notes);
- **in progress**: an open PR or active milestone is working on it;
- **pending**: not started; target crate and milestone are planned;
- **dropped**: deliberately not carried over (say why).

PR numbers refer to `Juergen74/StrictPDF`. Reference paths are relative to
`src/pdf/syntax/` unless they start with `src/` or `tests/`. Milestones are
those of MIGRATION_PLAN §6.

## Summary

| State | Rows |
|---|---:|
| ported | 3 |
| rewritten | 45 |
| in progress | 8 |
| pending | 17 |
| dropped | 10 |

## 1. Core, budgets, filters

| Capability | Reference | Target | State | PR | Notes |
|---|---|---|---|---|---|
| Byte spans, object ids, revision ids | `span`, parts of `error` | core | rewritten | #1 | `ByteSpan`, `ObjRef`, `RevisionId` |
| Three-state evidence (`Verified`/`Invalid`/`Incomplete`) | `Completeness` in many modules | core | rewritten | #1 | `Completeness` + `IncompleteReason`; add "invalid, then stopped early" (DESIGN_RATIONALE §1.4) |
| Provenance (selected/source/physical revision, decoded spans) | spread across modules | core | rewritten | #1 | `Provenance`, `DecodedSpan` |
| Work and retained-size budgets | `retained_budget`, `fallible_collection`, per-stage limits | core | rewritten | #1 | One `WorkBudget` + `RetainedBudget` instead of ~10 separate budgets |
| Bounded zlib/Flate decoding with checksum and trailing-data rejection | `src/pdf/filters/flate.rs` | filters | ported | #1, #15 | Thread-local test probe removed. #15: `inflate_prefix` gives the extent of a zlib stream followed by other bytes (inline image data) |
| PNG and TIFF predictors | `src/pdf/filters/flate.rs`, `flate` | filters | ported | #1 | Zero-row edge case fixed (`308e160`) |
| DecodeParms reading (→ predictor parameters) | `flate` | parser | rewritten | #4, #10 | Single `FlateDecode` only; other filters Unsupported. #10 exports `flate_predictor` for the document layer |
| Other filters (LZW, ASCIIHex, ASCII85, RunLength, CCITT, DCT, JBIG2, JPX) | none in owned code (PdfCraft only) | filters | pending | – | Needed for content and image checks (M4); decode only what rules need |

## 2. Parser (M1)

| Capability | Reference | Target | State | PR | Notes |
|---|---|---|---|---|---|
| Lexer with spans and limits | `lexer` | parser | rewritten | #2, #37 | #37: hexadecimal strings skip and count characters that are not digits (R-6.1.6-2) |
| Object parser (values, dictionaries keep duplicates) | `parser`, `value` | parser | rewritten | #2 | |
| Header, indirect objects, streams, direct and indirect `/Length` | `structure`, `indirect_objects` | parser | rewritten | #3, #14 | #14: streams with `/F` (external data) are delimited by `/Length` like any other and marked `Stream::external`, instead of failing the inventory; the document layer does not decode them |
| Classic xref, trailer, footer, historical footer | `xref` | parser | rewritten | #3 | Corpus smoke test added |
| Xref streams (`/W`, `/Index`, predictors) | `xref_stream` | parser | rewritten | #4 | |
| Object streams | `object_stream` | parser | rewritten | #4 | |
| Incremental revision chains (classic and stream) | `whole_file`, `xref`, `xref_stream` | parser | rewritten | #7 | Mixed and hybrid (`/XRefStm`) chains supported, which 0.8 did not |
| Whole-file physical inventory (every byte owned) | `whole_file` | parser | rewritten | #7, #8 | Physical part only; censuses move to verification. #8 adds `Inventory::parse_object` for re-reading an inventoried object |
| Content-stream tokenizer | `content` | parser | rewritten | #15 | `ContentParser`: operations with spans and inline image headers. Never searches for `EI`: the data end is computed (`inline_data_length`: unfiltered size from W, H, BPC and colour components, AHx/A85 end markers, Flate extent); other inline filters are Unsupported |
| Linearization dictionary and layout | `linearization`, `linearized_layout` | parser | rewritten | #50 | The first-page section and the main section it links forward to are one revision (`Revision::main`, `MainSection`), searched in `/Prev` order; the first-page trailer is the trailer, as veraPDF reads it. Updates after linearization chain back to the first-page section. `Inventory::linearization` keeps the dictionary and `/L`; layout checks against `/T`, `/E`, `/O` and hint data are not made (EDGE_CASES §8) |
| Linearization hint tables | `linearization_hints` | parser | pending | – | M6; no PDF/A-3b rule reads them, so not decoded until a consumer needs them |
| Object limits census (PDF/A §6.1.13 inputs) | `object_limits` | verification | rewritten | #13, #16 | #13: indirect-object count of the effective view (`ObjectCountFact`, R-6.1.13-7). #16: `SyntaxNote` census of every value in every revision's objects (direct and compressed) and trailers plus every content-stream operand and inline image header: 32-bit integers and Annex C reals compared exactly on the spelling (no floating point), decoded string and name lengths (A005), odd hex strings (R-6.1.6-1), non-UTF-8 names (fact only; R-6.1.8-1 uses the veraPDF name categories, #36) |
| Filter declaration census | `filter_declaration` | verification | rewritten | #14 | Stream filters: `DeclaredFilters` with chain position and the `Crypt` filter name (default Identity, as 0.8). Inline-image filters: `InlineImageFact` (#15), names kept as written |
| Encryption detection | `whole_file`, trailer | parser + document | rewritten | #8 | `Document::is_encrypted` from the effective trailer |
| Hybrid-reference files, PDF 2.0 syntax | not supported | parser | pending | – | 0.8 returned Incomplete |

## 3. Document model (M3)

| Capability | Reference | Target | State | PR | Notes |
|---|---|---|---|---|---|
| Effective xref per revision | `effective_xref` | document | rewritten | #8 | `Document::entry`/`entries` over `Inventory::entry_as_of`; free-list check reports problems as data instead of failing the snapshot |
| Effective trailer with carry-forward and ID rules | `effective_trailer` | document + verification | rewritten | #8, #13 | #8: Size, Root, Info, ID, Encrypt carried forward with source revision. #13: the permanent-ID equality check is the verification fact `PermanentIdChange` (references resolved in each revision's own view), evaluated by the supplementary check `ISO-32000-1:2008/14.4/permanent-file-identifier`; it never gates other stages |
| Effective PDF version (header vs catalog) | `effective_version` | document | rewritten | #12 | `Document::version`: header and `/Version` as facts, `effective()` takes the later one. Indirect `/Version` is followed (0.8: unsupported); any `n.m` name is read, judging which versions are allowed is left to verification/pdfa |
| Extensions dictionary | `extensions` | document | rewritten | #12 | `Document::extensions`: declarations (Type, BaseVersion, ExtensionLevel, other keys) and structural problems as data; PDF 2.0 arrays per prefix read; indirect fields followed. BaseVersion-vs-header comparison moves to verification |
| Reference resolver (direct and compressed) | `resolver` | document | rewritten | #8 | Explicit `Resolution` outcomes; compressed members in any revision (0.8: revision 0 only); decoded object streams cached against the retained budget; `null`/free/missing/stale references decided once as `Deref::Null` with cause |
| Document session / analysis context | `document_context`, `OwnedAnalysis` | document | rewritten | #8 | Thin `Document<'a>` borrowing input and inventory; lifetimes replace 0.8's runtime identity tokens |
| Revision selection and validation environment | `revision_validation_environment` | document | rewritten | #8 | `RevisionPolicy::{Latest, Exact}` |
| Catalog | `catalog` | document | rewritten | #8, #11 | Indirect `/Type` allowed; a wrong `/Type` is reported, not fatal. `/Pages` must be indirect (page-tree problem in #11) |
| Page tree | `page_tree` | document | rewritten | #11 | Iterative, bounded walk; problems (Count, Parent, Kids, types, revisits) recorded as data and the walk goes on where the page list stays defined; `/Parent` compared, never resolved (was quadratic on wide trees); #34: verification `PageBoxFact` reads page boundaries (Media/CropBox inherited) for R-6.1.13-11 |
| Inherited page attributes | `inherited_attributes` | document | rewritten | #11 | `page_attribute`: nearest holder first, `null` = absent, holder and `inherited` flag reported (TN0010 A002/A003) |
| Page attributes and boxes | `page_attributes`, `page_boxes` | document | rewritten | #11 | `page_box`: declared value kept, effective value clipped to MediaBox, defaults per §14.11.2. The size-limit rule (R-6.1.13-11) belongs to verification/pdfa |
| Resource entries and resource model | `resource_entries`, `resource_model` | document | rewritten | #12 | `resources`/`resource_category`/`resource_entries`: categories, container types, entry types, duplicate names, Pattern/ShadingType vs stream-or-dictionary. Indirect discriminators and ProcSet elements followed (0.8: unsupported); null and dangling entries count as absent |
| Stream access and decoding | `stream_evidence` (access part) | document | rewritten | #10 | `Document::stream`/`raw`/`decode`/`stream_objects`; whole-chain or nothing; Flate only (others Unsupported, raw bytes kept); dimension keys without a predictor no longer block decoding |

## 4. Verification facts (M4, by family)

| Capability | Reference | Target | State | PR | Notes |
|---|---|---|---|---|---|
| Stream evidence (lengths, EOLs, `/F` keys) | `stream_evidence` (evidence part) | verification | rewritten | #14 | `StreamFramingFact` and `StreamDeclarationFact` for every stream written in the file, all revisions, xref and object streams included (0.8: selected-effective indexed streams). Indirect values read in the stream's own revision through `Document::read_physical`. A final EOL that `/Length` counts is data: the stream then lacks the EOL before `endstream` (R-6.1.7.1-2), as in veraPDF and 0.8 |
| Object spacing and other physical occurrence censuses | `whole_file` (census part) | verification | rewritten | #13 | `ObjectFramingFact` for every directly written object of every revision (R-6.1.9-1); object-stream members have no framing. 0.8's two-revision census and its special cases are not needed: the inventory covers the whole file |
| File-level physical facts: header comment, bytes after `%%EOF`, `xref` keyword line, encryption | `native_validation` (inline evaluators) | verification | rewritten | #13 | `HeaderCommentFact`, `FileEndFact`, `XrefKeywordFact` (every classic revision), `EncryptionFact` (R-6.1.2-2, R-6.1.3-3, R-6.1.4-2, R-6.1.3-2). Read from bytes the inventory owns; stream-only files have no xref keyword facts, so R-6.1.4-2 is not applicable there |
| Content interpretation (page, Form, Type 3 CharProcs) | `content_interpreter` (13.5k lines) | verification | in progress | #15 | Split into `content::discovery` (pages, Form XObjects, tiling patterns, Type 3 CharProcs, annotation appearances with state dictionaries, soft-mask groups; every resource reachable, not only invoked ones; each stream scanned once), `content::scan` (decode, tokenize, per-stream state) and tables (`operators`, `inline`). Colour, font and text state follow with those families. Content in filters other than Flate is Unsupported |
| q/Q nesting | `graphics_nesting` | verification | rewritten | #15 | `ContentStreamFact` per stream (A004), page `/Contents` arrays as one stream; R-6.1.13-8 not applicable without any `q`, as 0.8. Tiling-pattern content counts too (0.8 did not reach it) |
| Undefined operators | `content_interpreter` (operator table) | verification | rewritten | #15 | `UndefinedOperatorFact` against the 73 operators of ISO 32000-1 Annex A, with the `BX`/`EX` section flag (R-6.2.2-1 fails either way). 0.8 never decided this rule on the corpus |
| Colour spaces (device, Cal, Lab, Indexed, Separation, DeviceN) | `colorspace`, `colorspace_semantics`, `devicen` | verification | in progress | #18 | #18: `ColourUseFact` for every device and ICCBased space content puts to use (colour operators, `cs`/`CS`, painted images, inline images, shadings), after default colour spaces of the stream's own resources (A028), through Indexed bases, Separation/DeviceN alternates and Pattern underlying spaces; once per stream, space and source. #32: `SpotColourFact` for Separation and DeviceN spaces (and DeviceN `/Colorants`), with DeviceN colorant descriptions and Separation definitions as comparable object shapes (R-6.2.4.4-1/2). Spaces in unused resources follow |
| ICCBased colour spaces and ICC header checks | `icc_based_colorspace` | verification | in progress | #17 | #17: `colour::icc::read_header` (size, `acsp`, reserved bytes, tag table inside the profile, as 0.8) for output profiles. #18: ICCBased spaces used in content (R-6.2.4.2-1), headers cached per profile |
| Output intents | `output_intents` | verification | rewritten | #17 | `OutputIntentFact` per `/OutputIntents` entry: `/S`, profile identity and ICC header, `/DestOutputProfileRef` (R-6.2.3-1 to -3). A profile that is not valid ICC or cannot be decoded leaves the family unknown, as 0.8 |
| Rendering intents | `rendering_intent` | verification | pending | – | |
| Functions type 0/2/3/4 | `function`, `function_type2*`, `function_type3*` | verification | pending | – | |
| ExtGState, TR/TR2, halftones | `extgstate`, `extgstate_tr`, `halftone_transfer_function` | verification | in progress | #21 | `ExtGStateFact` for every ExtGState in any reached resource dictionary (not only those `gs` invokes): TR, TR2, HTP, BM (name or first name of an array); `RenderingIntentFact` from `ri`, ExtGState `/RI`, image `/Intent` and inline-image `/Intent`.; #31: `HalftoneFact` for `/HT` and type 5 components (type, name, TransferFunction, colorant) |
| Font dictionaries | `font` | verification | in progress | #25 | `content::fonts`: `FontFact` for every font of a reachable resource dictionary (used or not, A011) and each Type 0 font's first descendant: Type, Subtype, BaseFont, FirstChar/LastChar, Widths length, Encoding (name, dictionary, CMap stream), descriptor Flags and the first embedded program stream with its Subtype; #26: CIDSystemInfo of CIDFonts (carried on their Type 0 font) and of embedded CMaps; #27: embedded CMap dictionary WMode and UseCMap, and the CMap program's `/WMode n def` and `usecmap` names; #28: CIDToGIDMap, and TrueType/OpenType programs (`content::sfnt`: table directory, hhea/hmtx presence, cmap encoding records, maxp numGlyphs). #29: the program each font kind reads (`content::type1`: eexec part, Subrs, charstring widths; `content::cff`: INDEXes, Top DICT, charset, FDSelect/Font DICTs; OpenType CFF tables), CharSet names, CIDSet bytes and CIDToGIDMap GIDs. #30: `content::text` TextShowFact (font and rendering mode of each text-showing operator, per content stream) and `FontKey`/descendant links. #41: `/Differences` items, and the Adobe Glyph List (`in_adobe_glyph_list`). #42: Widths values, MissingWidth, Type 3 CharProcs with their `d0`/`d1` widths; sfnt `head`, `hmtx`, cmap subtables (formats 0, 4, 6) and `post` names; `content::glyphs` GlyphFact for TrueType, Type 3 and unembedded simple fonts. #43: Type 1 program widths, FontMatrix and built-in encoding; CFF encodings, FontMatrix and Type 2 charstring widths; glyphs of Type 1 fonts with Type 1 or name-keyed CFF programs. #44: CMap codespaces and CID mappings (`CMapMappings`), CIDFont `/W` and `/DW`, CID-keyed CFF widths through FDSelect; glyphs of Type 0 fonts (predefined CMaps other than Identity pending). Glyphs follow |
| SFNT (TrueType) program checks | `sfnt`, `sfnt_cache` | verification | pending | – | `sfnt` is a clean leaf (4.8k lines); candidate for near-verbatim port |
| CMap parsing and CID limits | `pdf_cmap`, `cid_limit` | verification | rewritten | #27, #34 | `read_cmap_program`: WMode, usecmap names (#27) and the largest CID of `cidrange`/`cidchar` (#34, R-6.1.13-10) |
| Type 3 `.notdef` | `type3_notdef` | verification | pending | – | |
| Images, alternates, inline-image filters and interpolate | `image_alternates`, `inline_image_filter`, `inline_image_interpolate` | verification | in progress | #15 | #15: every inline image of every reached stream (0.8 stopped at the first per stream): R-6.1.10-1 and the supplementary interpolate check. #21: `XObjectFact` for every image and form XObject in reached resources, plus image `/Mask` and `/SMask` streams with their role (R-6.2.8-1..5, R-6.2.9-1..3) |
| JPX channels and embedded ICC | `jpx_channels` | verification | rewritten | #35 | `content::jpx`: JP2 header (ihdr, bpcc, colr) of images with `/JPXDecode` as their only filter, in `ImageEntries::jpx` with `has_colour_space` (R-6.2.8.3-1..5); embedded ICC profiles in `colr` are not read |
| Structure tree names | `mandatory_names` | verification | rewritten | #36 | `structure::StructureNameFact`: structure element `/S` and `/RoleMap` keys and name values from `/StructTreeRoot` (R-6.1.8-1, with font `/BaseFont` and spot colorant names); `lookup` holds the shared reading helpers of Catalog-rooted walks |
| Page transparency | `transparency` | verification | rewritten | #38, #39 | `content::transparency`: per-stream transparency state at painting operators during the scan, then painted forms, images, tiling patterns, Type 3 glyphs and annotation appearances judged per page (`PageTransparencyFact`, R-6.2.10-2). #39: tracker moved to `content::paint`, shared with overprint |
| Overprint with ICCBased CMYK | `overprint` | verification | rewritten | #39 | `content::overprint`: `CmykOverprintFact` for every path/text-painted side whose current space is ICCBased with /N 4, with OP/op and OPM; Form XObjects and Type 3 glyphs resolved with the state they are painted in (R-6.2.4.2-2) |
| Explicit resource association | `native_validation` (R-6.2.2-2 supplementary) | verification | rewritten | #40 | `content::inherited`: resource names per stream recorded by the scan, resolved per page through forms, patterns, Type 3 glyphs, soft masks and appearances; `InheritedResourceFact` for names taken from page-tree or page resources (R-6.2.2-2) |
| Document XMP metadata (historical revisions) | `historical_metadata`, `src/xmp.rs` | verification | in progress | #22 | `xmp::xml` is our own minimal namespace-aware XML reader (no `roxmltree`, no new dependency; DOCTYPE is a problem). `xmp::rdf` reads XMP's RDF serialization with the XMP Toolkit's structure and problems, as veraPDF uses it. `XmpPacketFact` for every `/Type /Metadata /Subtype /XML` stream of the selected revision (R-6.6.2.1-2..5, R-6.6.4-1..7). #23: extension schemas (R-6.6.2.3.2-1, R-6.6.2.3.3-1..18) evaluated in pdfa over the same tree. #24: property definitions and value types (R-6.6.2.3.1-1/2) with veraPDF's XMP 2005 tables (`xmp_predefined`, generated) and type model (`xmp_types`). Earlier revisions follow #42: the Catalog's `/Metadata` stream is the main packet whatever its Type and Subtype (veraPDF's MainXMPPackage); other streams count when typed as XMP. |
| Page metadata streams | `page_metadata` | verification | rewritten | #22 | No page-specific code: every metadata stream is a packet fact, `catalog` marks the document's |
| Annotations | `annotations` | verification | rewritten | #19 | `AnnotationFact` per entry of each page's `/Annots`: Subtype, F, zero-size Rect, AP keys and normal appearance kind (stream, state dictionary with its stream count), Widget `/FT` inherited through `/Parent`, A/AA presence (R-6.3.x, R-6.4.1-1). Wrongly typed values are recorded as such and judged as veraPDF reads them (a non-integer F is null; a missing Subtype fails R-6.3.1-1), where 0.8 left them indeterminate. An unreadable entry (key twice, unresolvable) leaves the annotation out and the family incomplete |
| Actions and action graph | `actions`, `action_graph` | verification | rewritten | #19 | `ActionFact` per action object (deduplicated by object id; first route kept as `ActionSource`) from OpenAction, Catalog/page/annotation/field `/AA` (only the trigger events of §12.6.3 for each holder, as 0.8 and veraPDF), annotation and outline `/A`, and `/Next` chains (one or an array, depth 32). Destinations are not actions. `AdditionalActionsFact` for the Catalog and pages with an `/AA` key (R-6.5.2-x). 0.8's edge list and alias identity checks are not needed for the rules |
| Outlines | parts of `action_graph` | verification | rewritten | #19 | Walked only for item `/A` actions: `/First` and `/Next` links as indirect references, each item once, depth 256. 0.8's outline structure verification (Count, Prev/Last consistency) is not ported; no rule needs it |
| Interactive forms | `interactive_forms` | verification | rewritten | #19 | `InteractiveFormFact` (AcroForm present, NeedAppearances true, XFA key, Catalog NeedsRendering true) and `FormFieldFact` per field: `/Fields` entries and kids with `/T` (veraPDF's field test), with `/AA` presence (R-6.4.1-2/3, R-6.4.2-x). Signature fields are a separate row |
| Signatures, signature references, PKCS#7 | `signatures`, `signature_references`, `pkcs7` | verification | rewritten | #33 | `PermissionsFact` (Catalog `/Perms` keys) and `SignatureFact` per `/V` dictionary of a field whose own or inherited `/FT` is `/Sig`: declared ByteRange, the expected range from the `/Contents` string's file position to the signed revision's `%%EOF` (+ one EOL), `/Reference` dictionary keys, and a minimal DER/BER PKCS #7 reader (SignedData certificate and SignerInfo counts; nothing is verified) |
| Permissions dictionary | `permissions` | verification | pending | – | R-6.1.12-x |
| Embedded files and associated files (`/AF`) | `src/checks/attachments.rs` (PdfCraft route) | verification | rewritten | #20 | Written fresh (the 0.8 route was pdfcraft). `FileSpecFact` for every dictionary with `/Type /Filespec` reachable from the trailer's Root and Info, and every value of the `/EmbeddedFiles` name tree (both, as veraPDF): EF key, string F and UF, AFRelationship, and whether some reachable `/AF` array refers to it (veraPDF registers `/AF` from nearly every owner, so every `/AF` counts). `EmbeddedFileFact` per stream of `/EF` with its MIME `/Subtype` (R-6.8-1 to -4) |
| Optional content | none | verification | rewritten | #20 | `OptionalContentConfigFact` for `/D` and each `/Configs` dictionary: Name string, duplicate name, groups missing from `/Order` and `/AS` presence (R-6.9-1 to -4). Groups are matched by `/Name` string, as veraPDF does, not by object |
| Logical structure (6.7) | none | verification | pending | – | Not in the 3b profile's required set; check before starting |

## 5. PDF/A evaluation and public API

| Capability | Reference | Target | State | PR | Notes |
|---|---|---|---|---|---|
| Rule registry and outcome aggregation | `native_validation` | pdfa | in progress | #9, #13 | `Rule` trait, `Profile::pdfa3b` (146 of 146 rules after #42; the glyph rules are partial: predefined CMaps other than Identity pending after #44), demand-driven `EvidenceRequest`; rules never read bytes or objects. #13: shared `each`/`single` evaluation (a violation survives incomplete evidence; no subject = not applicable) and supplementary checks (`Rule::supplementary`, not counted in coverage) |
| Document rule evaluators | `native_document_validation` | pdfa | pending | – | |
| Font rule evaluators | `native_font_validation` | pdfa | in progress | #25 | `rules::fonts`: R-6.2.11.2-1..7, R-6.2.11.3.3-1, R-6.2.11.6-3; #26: R-6.2.11.3.1-1; #27: R-6.2.11.3.3-2, -3 |
| Supplementary ISO checks (4) | spread across modules | pdfa | pending | – | See PDFA_RULE_NOTES §5 |
| Compliance status aggregation | `src/validator.rs::status` | pdfa / facade | ported | #9 | `strictpdf_pdfa::status`, with the 0.8 test |
| Report types | `src/report.rs` | facade | rewritten | #9 | Typed `Location` (with decoded span), per-rule `RuleSummary`, `Coverage` |
| Public `validate_pdfa3b` | `src/validator.rs` | facade | rewritten | #9 | Runs parser → document → verification → pdfa; never `Compliant` until the profile is complete |
| PDF/A-3b profile coverage: 146 rules | 3 impl / 89 partial / 54 none | pdfa | in progress | #42, #45 … #49 | All 146 evaluated since #42. #45: correctness measured against the veraPDF PDF_A-2b/3b test files by `tools/conformance` (916 of 998 as expected; deviations in `tools/conformance/expected.txt`). #46: undefined operators and colour use only in content that is run (A010); transparency group `/CS` as colour use: 917 of 998 as expected, 13 deviations explained, 68 open. #47: initial DeviceGray when painting before any colour is set; inline `/I` in R-6.2.8-3; conformance ignores R-6.6.4-2 for 2b files only for part 2: 921 expected, 13 explained, 64 open (no Missed left). #48: the 18 wrong-clause files explained; xref streams need not list themselves: 947 expected, 31 explained, 20 open (all Undecided). Also #48: a parse stop at a defect §6.1.4/§6.1.7.1 names fails that rule (`ParseStopFact`); a page without `/Contents` is scanned as empty; 954 expected, 36 explained, 8 open (all Undecided; the 4 strict-parser stops explained). #49: an output profile that does not decode or is shorter than its header fails R-6.2.3-1: 955 expected, 36 explained, 7 open (all linearized, M6). #50: linearized files: 958 expected, 40 explained, none open (the 4 linearized permission files stop at a one-byte generation field for object 0). Per-rule notes in PDFA_RULE_NOTES §4 |

## 6. Dropped

| Capability | Reference | Why |
|---|---|---|
| PdfCraft tolerant reader and diagnostics adapter | `src/pdf/{reader,strict,structural,streams,evidence,mod}.rs` | Tolerant repair destroys evidence; banned by `deny.toml` |
| PdfCraft metadata and attachment checks | `src/checks/{mod,metadata}.rs` | Built on `pdfcraft_cos`; logic re-expressed in verification |
| PdfCraft preflight (`pdfcraft.pdfa.*` ids) | `src/validator.rs`, vendor | Replaced by owned rule ids |
| Vendored PdfCraft crates | `vendor/pdfcraft-*` | Not carried over |
| Owned-vs-PdfCraft shadow comparison | `shadow_comparison_tests.rs` | Replaced by the corpus diff harness |
| PdfCraft instrumentation | `docs/implementation/PDFCRAFT_INSTRUMENTATION.md` | No PdfCraft |
| Thread-local failure probes | `flate`, `resolver`, `whole_file` | Use budget-based fault injection |
| Runtime-comparison sample generators | `generate_*_samples` ignored tests | One-off research tools for veraPDF comparisons; recreate only if needed |
| Experimental patches | `scripts/experiments/*.patch` | Historical |
| Assessment and audit documents as files | `docs/assessments`, `docs/audits` | Stay readable in the reference; knowledge harvested into `docs/knowledge/` |
