# Design rationale and pitfalls from 0.8

**Status:** harvested 2026-12-14 from `StrictPDF-reference` (0.8.192, commit
`881f475`). This records *why* the reference made its choices, which ones the
rewrite keeps, and which ones it should not repeat. ARCHITECTURE.md and
API_DESIGN.md are the binding documents; this file is background for them.

## 1. Principles worth keeping

### 1.1 Three evidence states, and never a default pass

Every stage returns `Verified`, `Invalid` or `Incomplete` for the scope it
checked. Unsupported features, ambiguity, limits and missing prerequisites are
`Incomplete`, never an empty success. The public status follows one small
function that the reference got right and the rewrite should copy as is
(`src/validator.rs::status`):

- a proven violation gives **NonCompliant**, even if other parts are unknown;
- **Compliant** needs complete parsing *and* every applicable rule decided;
- everything else is **Indeterminate**.

Why: veraPDF reports a rule with zero target objects as "passed" in its
summary (`assessments/VERAPDF_RUNTIME_MODEL_ASSESSMENT.md`). StrictPDF's
selling point is that it never does that.

### 1.2 Prove ownership before calling something invalid

A byte sequence that *looks* like an xref, `%%EOF` or object header may sit
inside a stream, string or unindexed gap. The reference repeatedly found
false `Invalid` results where it judged such bytes before proving which object
owned them. Rule: only bytes that a whole-file walk has assigned to an object
or section can be evidence of a contradiction; anything else is `Incomplete`
(`audits/INCREMENTAL_UPDATES_ADVERSARIAL_AUDIT.md`).

### 1.3 No search, no repair, no fallback

Offsets are followed exactly. There is no "search for `obj` nearby", no
whole-file scan for `startxref`, no reconstruction of a broken xref. A
tolerant reader (PdfCraft, PDF.js, QPDF) answers "what did the author mean";
a validator must answer "what is in the file". The PdfCraft route showed why:
silent lexer recovery, dictionary-key collapse, `get` turning errors into
`null`, and length rewriting all destroyed evidence before any rule could see
it (`assessments/PARSER_RELIABILITY.md`, `assessments/METADATA_VALIDATION.md`).

### 1.4 A proven violation survives later incompleteness

Three separate audits found the same bug: a stage established a violation,
then ran out of budget or hit an unsupported value, and returned `Incomplete`,
which threw the violation away (`audits/PAGE_ATTRIBUTES_…`,
`audits/RESOURCE_MODEL_…`, `audits/EFFECTIVE_TRAILER_…`). The fix in every
case was to carry "invalid, and evaluation stopped early" as its own state.
In the rewrite this belongs in the shared result type from day one, so no
module can get it wrong.

### 1.5 Keep provenance with every fact

Each fact carries: selected revision, object number and generation, the
revision of the xref entry, the revision of the physical definition (or the
object-stream container and member index), and a span. Spans must say which
coordinate space they are in: **file offsets** or **decoded-stream
offsets**. Never retag an inherited object as if it were defined in the
current revision, and never invent a file offset for decoded bytes
(`architecture/OWNED_ANALYSIS_SESSION_DESIGN.md` §Provenance contract).

### 1.6 Reserve before you allocate or decode

Charge the budget *before* parsing, inflating, allocating or traversing.
A failed charge keeps earlier charges spent and leaves the positive remainder
usable. Several false-Verified results in the audits were budget bypasses:
zero-page trees that allocated buffers for free, wide dictionaries charged
per key instead of per comparison, PNG predictors needing 2× scratch, and a
classic chain whose two phases each fit half the budget but not together.

### 1.7 Bind derived objects to the document that made them

0.8 let a `PageTree` from one context be used with another context of a
different file or revision (latent bug). It fixed this with a private `Arc`
identity token checked at each hand-off. In the rewrite the lifetime of
`Document<'a>` should make this impossible at compile time; where runtime
handles remain (caches, ids), include the document identity.

### 1.8 Observe in one layer, judge in another

0.8 rule types (`RuleOutcome`, `RuleResult`) were imported by 25 evidence
modules, so evidence and judgement mixed and every evidence change risked
rule regressions. The rewrite's split (verification produces facts, pdfa
evaluates rules) is the main architectural correction. A useful test: a
verification fact should make sense to someone who has never heard of PDF/A.

## 2. Pitfalls not to repeat

### 2.1 Never wiring the owned code to the public API

The owned parser and evaluator grew to ~200k lines behind `#[allow(dead_code)]`
while `validate_pdfa3b` stayed on PdfCraft and always answered
`Indeterminate`. Nothing exercised the owned code end to end, so interface
problems surfaced late. This is why the rewrite has the M2 vertical slice.

### 2.2 Too many separate budgets

0.8 ended up with a parser input limit, token limits, per-phase work limits
(half for xref, half for trailer), a resolver allowance per context, a
retained-size budget, an SFNT aggregate (256 Mi units), a cmap allowance
(64 Mi), an SFNT cache (64 entries / 4 MiB), content-interpreter limits and
page-tree limits, each with its own accounting rules. No one could say what
the total bound was, and "which budget ran out?" needed instrumentation.
Keep one `WorkBudget` and one `RetainedBudget` per validation (both already
in `strictpdf-core`), with structural caps (depth, entry counts) as the only
extras, and make every limit result name the budget that ran out.

### 2.3 Quadratic work estimates

`in-use entries × input bytes` as a work estimate made a normal 4 MB file with
40k objects hit the limit (`isartor-6-1-12-t01-fail-a.pdf`). Estimates must
be close to linear in the real work.

The rewrite repeated the mistake twice before it was fixed: the parser's
`verify_entries` checked the same product against its own limit, and each
Flate decode reserved its worst case (input plus twice the 16 MiB stream
limit, about 32 MiB) from the shared work budget, so the eighth Flate stream
of any file ran the default 256 Mi budget out. Now `verify_entries` charges
the shared `WorkBudget` the bytes each object parse read, and a decode is
capped by the remaining budget and charged the bytes it actually touched
(`flate::decode_counted`). Charge what was done; use a worst case only as a
cap.

### 2.4 Test hooks in production code

Thread-local failure probes in `flate`, `resolver` and `whole_file` existed
only for tests. Use budget-based fault injection (a tiny budget) instead.

### 2.5 Letting a base-PDF finding gate PDF/A evidence

The trailer check for "original `/ID` elements must be equal" was right
under ISO 32000-1 §14.4, but it marked the whole trailer `Invalid`, and every
later stage refused to run. Result: 169 of 288 corpus files never reached a
page tree. A base-PDF violation should be a finding with provenance; stages
that do not depend on the violated property must still run.

### 2.6 One giant module per concern

`content_interpreter.rs` (13.5k lines), `whole_file.rs` (7k) and test files of
17k–22k lines were hard to review and to change. Keep modules small and give
tests their own files per behaviour.

### 2.7 Documentation sprawl and drifting numbers

0.8 had ~3 MB of assessment Markdown, several files over 200 KB. Counts
drifted: the same status file says 91, 92 and 85 native rule ids in different
places. Generate counts from code (a test that lists rule ids), keep docs short,
and link to the reference repo for the long-form research instead of copying it.

### 2.8 Using corpus filenames as truth

veraPDF corpus names say `pass`/`fail` for **one** rule, often for another
PDF/A part (Isartor is PDF/A-1b; many TWG files are PDF/A-2). They are not
expected results for every rule of PDF/A-3b. Use them only for the rule they
name, and the frozen 0.8 baseline only for regression detection.

### 2.9 Reparse-at-offset was deliberate, caching was not decided

0.8 parsed indexed objects during the whole-file walk and again on
resolution, as a defence-in-depth consistency check. If the rewrite adds an
object cache, measure first and keep the check that a resolved object matches
its inventoried span.

## 3. Standards interpretation decisions

These were owner-approved or evidence-backed decisions in 0.8. Carry them
over unless there is a reason to revisit; record any change in the rule notes.

| Topic | Decision | Basis |
|---|---|---|
| Authority order (as applied in practice, not written down as one rule) | ISO 19005-3 text, then ISO 32000-1 as incorporated by §5.1, then TN0010 ISO-WG interpretations, then the pinned veraPDF profile, then veraPDF runtime behaviour | evidence levels in `standards/PDFA3B_STANDARDS_CROSSWALK.md` and `standards/PDFA3B_SOURCE_AND_UNCERTAINTY_REGISTER.md` |
| Pinned profile | veraPDF-validation-profiles `fc5a92f2…`, PDFA-3B.xml, 146 rule ids, SHA-256 `fc6f5c9c…dbc17` | `IMPLEMENTATION_STATUS.md` |
| `FDecodeParms` vs `FDecodeParams` | The profile checks one spelling, the ISO text prints the other; check both | R-6.1.7.1-3 notes |
| Named-resource rule R-6.2.2-2 | Resources must be explicitly associated (TN0010 A002/A003), so page-tree-inherited resources do not count | crosswalk |
| JPX embedded ICC | Supplementary failure-only check under §6.2.8.3, not the pinned ICC version cut-off | JPX assessment |
| Inline image `/I true` | Supplementary failure-only check under §6.2.8.1 | status file |
| Annotation `/F` reserved bits | Supplementary check via ISO 32000-1 §12.5.3 | status file |
| Supplementary checks | Fail-only, carry an ISO clause id (`ISO-19005-3:2012/6.2.8.1/...`), never counted as profile rules | status file |
| veraPDF as oracle | Development and CI only, never a runtime dependency; disagreements are investigations | `architecture/PDF_A3B_GAPS.md` |
| Licensed texts | ISO/ICC PDFs and text extracts stay out of git; point to the local path | MIGRATION_PLAN §1 |

## 4. Lessons from PdfCraft (not ported)

- Its "strict" Flate path still accepted missing or wrong zlib checksums and
  raw deflate; StrictPDF checks the full zlib wrapper.
- `get` on a broken reference returned `null`; always use an API that
  distinguishes "absent", "null" and "could not resolve".
- The tolerant reader removed `/Encrypt` while opening; trailer facts must be
  read from the original bytes first.
- Its preflight rule ids (`pdfcraft.pdfa.*`) leaked into the public report.
  StrictPDF's ids are the profile ids plus `ISO-…` ids for supplementary checks.
- The shadow-comparison tests (owned vs PdfCraft) were useful while both
  existed; in the rewrite, compare against the frozen baseline and veraPDF
  instead.
