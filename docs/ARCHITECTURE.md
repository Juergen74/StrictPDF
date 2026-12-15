# StrictPDF architecture

**Status:** written 2026-12-14 before any code; reviewed 2026-12-15. All
seven crates exist and follow this layout; milestone status is in
[MIGRATION_PLAN.md](MIGRATION_PLAN.md) §6. Companion documents: [API_DESIGN.md](API_DESIGN.md) and [MIGRATION_PLAN.md](MIGRATION_PLAN.md).

## 1. Purpose

StrictPDF is an independently owned Rust implementation that decides whether a
PDF file conforms to a normative profile. The first profile is PDF/A-3b
(ISO 19005-3:2012). PDF/A-2b, PDF/A-3u, PDF/UA and others should be addable
later without touching the parser or the evidence engine.

The previous implementation (0.8.192, kept read-only in the private `StrictPDF-reference` repository)
proved most of the hard parts. Its problem was shape, not knowledge: the public
API ran on the external PdfCraft parser while the owned parser sat privately
beside it, unconnected, and evidence collection and rule evaluation were mixed
together inside the same modules. This rewrite keeps the knowledge and fixes
the shape.

## 2. Principles

1. **One parser, owned by us.** No PdfCraft crate, vendored or remote, appears
   anywhere in the dependency graph, including dev-dependencies.
2. **Layers depend downwards only.** A lower layer never names a type from a
   higher one. This is enforced by tooling, not by convention (section 6).
3. **Facts before judgements.** Parser, document and verification layers
   establish facts. Only the PDF/A layer says *passed* or *failed*.
4. **Incomplete is a first-class answer.** Every layer can say "I could not
   establish this, and here is why". Incompleteness can never turn into
   `Compliant`. A confirmed violation is never lost because something else
   could not be inspected.
5. **Provenance end to end.** Every fact can be traced to a byte span, an
   object reference and a revision.
6. **Bounded by construction.** All work and memory is charged against
   explicit budgets. Exhausting a budget produces an incomplete result, never a
   panic, hang or unbounded allocation.
7. **Requirement-driven model.** The document model grows only when a rule
   needs it. No general-purpose PDF object graph for its own sake.
8. **No unsafe code, no panics on input.** `#![forbid(unsafe_code)]` in every
   crate. Malformed input yields diagnostics.

## 3. Workspace layout

```
StrictPDF/
├── Cargo.toml                    # workspace manifest only
├── deny.toml                     # dependency rules (section 6)
├── crates/
│   ├── strictpdf-core/           # shared primitives, tiny
│   ├── strictpdf-filters/        # stream decoders (Flate, LZW, ASCII, RunLength, predictors)
│   ├── strictpdf-parser/         # bytes -> syntax + physical structure
│   ├── strictpdf-document/       # syntax -> resolved, revision-bound document
│   ├── strictpdf-verification/   # document -> facts with provenance
│   ├── strictpdf-pdfa/           # facts -> PDF/A rule outcomes and report
│   └── strictpdf/                # public facade: validate_pdfa3b + report types
├── tools/
│   ├── conformance/              # verdicts on the veraPDF PDF_A-2b/3b test files
│   ├── corpus-diff/              # harness comparing old and new results
│   ├── layer-check/              # asserts the dependency edges (section 6)
│   ├── test-pdf/                 # PDF writer for test fixtures (dev-dependency)
│   └── ci-runner/                # self-hosted CI runner image
├── tests/curated/                # list and hashes of the 33 curated veraPDF files, 2 linearize fixtures
├── tests/corpus/                 # git-ignored; filled by tools/fetch-test-corpus.sh
├── tests/baseline/               # frozen 0.8.192 results for corpus-diff
└── docs/
```

## 4. Layers and dependency direction

```
strictpdf-core
      ▲
strictpdf-filters
      ▲
strictpdf-parser
      ▲
strictpdf-document
      ▲
strictpdf-verification
      ▲
strictpdf-pdfa
      ▲
strictpdf  (facade)
```

Each crate may depend on any crate below it, never on one above or beside it.
Only the facade is meant for users and carries a stability promise; the
inner crates are for testing and reuse and stay 0.x with no promise. All are
`publish = false` for now (section 8).

### 4.1 strictpdf-core

Shared vocabulary that at least two crates genuinely need. Starts with:

- `ObjRef` (object number + generation), `RevisionId`, `ByteSpan`
- `Budget` / `WorkBudget` and the charge/exhaustion types
- `Completeness` and `IncompleteReason`
- `Provenance` (span, object, revision, and optional decoded-stream coordinate)

Rule for growth: a type moves into core only when two crates need the *same*
type. Core has no dependencies except `std`.

### 4.2 strictpdf-filters

Stream decoders with explicit output limits and counted work: Flate and LZW
(with PNG/TIFF predictors), ASCIIHex, ASCII85 and RunLength, plus finding where
inline JPEG data ends. Image filters are not decoded. Pure functions over bytes:
they know nothing about PDF objects. The parser builds decode parameters from
dictionaries and calls in.

Why a separate crate below the parser: cross-reference streams and object
streams are themselves Flate-compressed, so the parser needs decoding, and so
do the document and verification layers. A single home below all of them is
the only place that avoids duplication. This is also where `flate2` is
confined.

### 4.3 strictpdf-parser

Bytes to syntactic structures, conservative and generic.

- Lexer, object parser, located values (every value carries its `ByteSpan`)
- Header, body, trailer, `startxref`
- Classic xref tables, xref streams, object streams
- Incremental-update chain discovery (the physical revisions)
- Physical object inventory (which bytes belong to which object)
- Linearized files: the first-page and main sections read as one revision;
  the linearization dictionary is kept, hint tables are not decoded because
  no rule reads them
- Content-stream tokenizer (operands + operators, no interpretation)
- Syntax diagnostics with spans

Knows nothing about Catalogs, pages, fonts, or PDF/A. Never decides whether a
file is "valid"; it reports what it found and where.

### 4.4 strictpdf-document

Syntax to a resolved, revision-bound document.

- Effective xref and trailer per revision, effective PDF version
- Revision selection policy
- Object resolution with explicit outcomes (resolved, free, missing,
  generation mismatch, cycle, budget exhausted)
- Stream access: declared filters, decoding through `strictpdf-filters`,
  decoded-byte provenance
- Catalog, page tree, inherited page attributes, page boxes
- Resource dictionaries and their categories

Kept deliberately thin. It provides navigation and resolution; it does not
interpret content, fonts, or colour.

### 4.5 strictpdf-verification

Document to verified facts. This is the evidence engine.

- Physical integrity facts (inventory completeness, spacing, delimiters,
  filter declarations, object limits)
- Content interpretation: graphics state, operator sequencing, nesting,
  Form XObjects, Type 3 CharProcs, inline images
- Colour: colour spaces, Separation/DeviceN, ICCBased, output intents, ICC
  header parsing
- Functions (Types 0, 2, 3, 4 as needed)
- Fonts: font dictionaries, embedded programs (SFNT), CMaps, CID limits
- Images: alternates, JPX channels and embedded ICC
- Metadata: XMP packets, Info dictionary, history across revisions
- Annotations, actions, action graph, interactive forms, signatures,
  permissions, embedded files

Its outputs are *observations*: "page 3 uses DeviceRGB at this span without a
matching output intent", never "rule 6.2.4.3 failed". It is profile-neutral:
PDF/A-2 or PDF/UA can consume the same facts.

Embedded-format parsers (SFNT, CMap, ICC header, JPX boxes, PKCS#7) start as
modules here. Any that grows large or is needed elsewhere can become its own
leaf crate later.

### 4.6 strictpdf-pdfa

Facts to normative outcomes.

- Rule catalogue for ISO 19005-3 (PDF/A-3b first), with clause references and
  the pinned veraPDF profile id as a cross-reference
- Per rule: applicability, the evidence it requires, and its evaluation
- Outcomes: `Passed`, `Failed`, `Indeterminate`, `NotApplicable`,
  `Unsupported`
- Aggregation into a conformance status and diagnostics

Every rule declares which facts it needs. The engine asks verification for
exactly those facts, which keeps verification work demand-driven.

### 4.7 strictpdf (facade)

The only crate users depend on. Exposes `validate_pdfa3b`, a configurable
`Validator`, `Limits`, and the report types. Re-exports nothing from the
inner crates: every public type is the facade's own, so the inner crates can
change without changing the facade's API.

## 5. Cross-cutting concerns

**Budgets.** A single `WorkBudget` is created per validation run and passed
down. Each layer charges against it, the parser's inventory construction
included (section, object and gap bytes read, xref and object stream
decodes), so the public `Limits` bound the whole run. Charges are the work
done; a worst case is used only to cap an operation before it starts. The
inventory's region, object and compressed-member lists are held against the
retained-bytes budget for as long as the inventory lives: one region per
white-space or comment run can outgrow the input many times over. Exhaustion yields
`Completeness::Incomplete(BudgetExhausted { .. })` at the point it happened.
Caches (for example SFNT parsing) live in the layer that owns the work, not in
the document context.

**Errors vs. findings.** Rust `Result` errors are for the caller's mistakes
(bad options) and I/O. Problems *in the PDF* are diagnostics and facts, never
`Err`.

**Wording.** Below the pdfa crate, a structural departure from ISO 32000-1
is a *problem* (`PageTreeProblem`, `EntryProblem`, …) and a recorded
observation is a *fact*. *Finding* and *violation* are reserved for PDF/A
rule results in the pdfa crate and the report.

**Determinism.** Same bytes and options give the same report, byte for byte.
Ordered maps (`BTreeMap`) where output order matters.

**Test hooks.** No thread-local failure injection in production code. Fault
injection goes through the budget and through explicit test-only constructors.

## 6. Enforcing the rules

- `deny.toml` (cargo-deny):
  - `bans.deny` lists every `pdfcraft*` crate, so it can never re-enter.
  - `bans.deny` entries with `wrappers` restrict each inner crate to its
    allowed dependents. For example `strictpdf-pdfa` may only be depended on by
    `strictpdf`; `strictpdf-verification` only by `strictpdf-pdfa` and
    `strictpdf`.
- A workspace test (`tools/layer-check`, reading `cargo metadata`) asserts the
  exact edge list in section 4, as a second line of defence that also runs
  locally.
- CI: `fmt --check`, `clippy -D warnings`, `test --workspace --locked`,
  layer check, `cargo deny check`, on MSRV and stable. Linux jobs run on a
  self-hosted runner ([CI_RUNNER.md](CI_RUNNER.md)); Windows runs weekly and
  on demand. A nightly `Conformance` workflow runs `tools/conformance` and
  `tools/corpus-diff` on the full veraPDF corpus.

## 7. What is explicitly out of scope

- Rendering, editing or writing PDFs
- Encryption beyond detecting it (PDF/A forbids it)
- A general-purpose PDF object model
- ISO 32000-2 (PDF 2.0) until a profile needs it

## 8. Decisions

Settled in the code so far:

1. Crate names: `strictpdf-*`.
2. Every crate is `publish = false` for now; whether inner crates go to
   crates.io later is still open.
3. Corpus oracles: the frozen 0.8 baseline (`tools/corpus-diff`) and the
   veraPDF test-file names (`tools/conformance`); see MIGRATION_PLAN §5.
4. The public report does not keep the 0.8.x field shape (API_DESIGN §8).
