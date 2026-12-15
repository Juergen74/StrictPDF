# StrictPDF migration plan

**Status:** written 2026-12-14, reviewed 2026-12-15. M0 to M5 are done
and M6 has begun (linearized files, #50); see §6. Based on a survey of `StrictPDF-reference`
(package `strictpdf` 0.8.192, commit `881f475`). The reference stays read-only;
nothing here edits it.

## 1. Rules for migrating

1. Migrate **capabilities**, not files. Each item is re-read, re-shaped to the
   new layer boundary, and re-tested. Copying a module wholesale is allowed
   only for leaf code with no project-internal imports (for example the SFNT
   reader or the Flate predictor code) and must still pass review.
2. Bring the **tests** with the capability. The reference has around 120k lines
   of focused regression and adversarial tests; they are the most valuable
   asset. Port the fixtures and expectations, rewrite the harness calls.
3. Nothing that imports `pdfcraft_*` is migrated, not even as a test.
4. Every migrated module loses its `RuleOutcome`/`RuleResult` imports below
   the PDF/A layer: those modules are split into an *observe* half
   (verification) and an *evaluate* half (pdfa).
5. ISO and ICC reference texts in `docs/references` are licensed material and
   git-ignored in the reference. Do not copy them into the new repository;
   point to the local path.

## 2. PdfCraft map: exactly where it is used

The "comparison crate" is PdfCraft itself: the owned parser was shadow-tested
against it.

| Location in reference | PdfCraft use | Action |
|---|---|---|
| `Cargo.toml` | `pdfcraft-cos`, `pdfcraft-preflight` (vendored path deps), `pdfcraft-filters` (git rev `3e30645`) | Do not carry over |
| `vendor/pdfcraft-{cos,content,model,preflight}` | Vendored copies, plus `pdfcraft-crypt` transitively | Do not carry over |
| `src/validator.rs` | The public `validate_pdfa3b` runs entirely on the PdfCraft route | Replace with the new facade |
| `src/pdf/{reader,strict,structural,streams,evidence,mod}.rs` | Tolerant PdfCraft reader, diagnostics adapter, resolve/decode helpers | Do not migrate. Ideas only (see 3.6) |
| `src/checks/{mod,metadata,attachments}.rs` | Metadata and attachment checks on `pdfcraft_cos::Document`; `pdfcraft_preflight::verify` produces `pdfcraft.pdfa.*` findings | Re-implement on the owned stack; logic is a useful reference |
| `src/pdf/syntax/shadow_comparison_tests.rs` | Owned-vs-PdfCraft comparison tests | Do not migrate |
| `tests/basic_tests.rs`, `tests/parser_reliability.rs` | Assert `pdfcraft.pdfa.*` rule ids, use `pdfcraft_cos` | Re-express the scenarios only |
| `tests/metadata_tests.rs`, `tests/attachments_tests.rs` | Go through the PdfCraft public route | Re-express the scenarios only |

The owned stack under `src/pdf/syntax/` is otherwise **PdfCraft-free**. It is
private (`#[allow(dead_code)]`) and was never connected to the public API.
It reaches outside its folder in only two places, both clean:

- `src/pdf/filters/flate.rs` (uses `flate2`): becomes `strictpdf-filters`.
- `src/xmp.rs` (processing-instruction attribute parser): moves to verification.

Guard against regressions: `deny.toml` bans `pdfcraft*` (ARCHITECTURE §6).

## 3. Capability map (reference → new crate)

The live per-capability status (ported, rewritten, in progress, pending,
dropped, with PR numbers) is kept in
[knowledge/CAPABILITY_LEDGER.md](knowledge/CAPABILITY_LEDGER.md). The tables
below are the original plan.

Quality: **A** solid and well tested, port mostly as is; **B** sound logic,
needs restructuring; **C** reference for ideas only.

### 3.1 core and filters

| Reference module | Lines (code / tests) | Target | Quality | Notes |
|---|---|---|---|---|
| `span`, `retained_budget`, `fallible_collection` | 16 / 114 / 123 | core | A | Budget types become `WorkBudget` |
| `error` (partly) | 406 | core + parser | B | Split generic reasons from syntax error kinds |
| `src/pdf/filters/flate.rs` | 258 / 146 | filters | A | Remove thread-local test probe |
| `syntax/flate` (DecodeParms reading) | 230 / 133 | parser | A | Builds `DecodeParams` |

### 3.2 parser

| Reference module | Lines (code / tests) | Quality | Notes |
|---|---|---|---|
| `lexer`, `parser`, `value`, `structure` | 541, 610, 187, 747 / ~1.9k | A | Core of the first milestone |
| `xref`, `xref_stream`, `object_stream` | 1090, 832, 841 / ~4.4k | A | |
| `whole_file` | 7080 / 1858 | B | Split: physical inventory stays here; occurrence censuses (object spacing, filter occurrences) move to verification |
| `linearization`, `linearization_hints`, `linearized_layout` | 470, 1420, 1187 / ~5.5k | B | Physical facts only; later milestone |
| `content` (tokenizer) | 467 / 313 | A | Content-stream tokenizer |
| `indirect_objects` | 62 / 73 | B | Imports rule types; split |

### 3.3 document

| Reference module | Lines | Quality | Notes |
|---|---|---|---|
| `effective_xref`, `effective_trailer`, `effective_version` | 393, 384, 254 | A | |
| `resolver` | 1602 | B | Today depends on `document_context` (cycle); invert |
| `document_context` | 1085 | B | Holds SFNT cache and interpreter limits; strip to a thin `Document` |
| `catalog`, `page_tree`, `inherited_attributes`, `page_attributes`, `page_boxes` | ~2.2k | A/B | `page_boxes` imports rule types |
| `resource_entries`, `resource_model` | 473, 781 | A | |
| `stream_evidence` (access/decode part) | 1614 | B | Split stream access (document) from evidence (verification) |
| `extensions`, `revision_validation_environment` | 529, 112 | B | |

### 3.4 verification

| Area | Reference modules | Quality | Notes |
|---|---|---|---|
| Content interpretation | `content_interpreter` (13.5k), `graphics_nesting` | B/C | Biggest refactor. Produces page-shaped evidence and rule results together; rebuild as a fact producer |
| Colour | `colorspace`, `colorspace_semantics`, `devicen`, `icc_based_colorspace`, `output_intents`, `rendering_intent` | B | Several import rule types |
| Functions | `function`, `function_type2*`, `function_type3*` | A/B | |
| ExtGState | `extgstate`, `extgstate_tr`, `halftone_transfer_function` | B | |
| Fonts | `font`, `sfnt`, `sfnt_cache`, `pdf_cmap`, `cid_limit`, `type3_notdef` | A (sfnt, cmap) / B | `sfnt` (4.8k) is a clean leaf |
| Images | `image_alternates`, `jpx_channels`, `inline_image_*` | B | |
| Metadata | `historical_metadata`, `page_metadata`, `src/xmp.rs` | B | 0.8 used `roxmltree`; the rewrite has its own minimal XML reader (decided 2026-12-14, #22) |
| Interactive | `annotations`, `actions`, `action_graph`, `interactive_forms` | B | All import rule types |
| Security | `signatures`, `signature_references`, `pkcs7`, `permissions` | B (pkcs7 A) | |
| Physical facts | `filter_declaration`, `object_limits`, parts of `whole_file` | B | |

### 3.5 pdfa

| Reference module | Lines | Quality | Notes |
|---|---|---|---|
| `native_validation` | 6642 | B | Rule registry, outcome types, aggregation; 91/146 pinned profile rules with partial predicates |
| `native_document_validation`, `native_font_validation` | 5781, 2127 | B | Evaluation halves of document/font rules |
| `src/validator.rs::status` | small | A | Status aggregation logic, carry over verbatim |
| `src/report.rs` | 61 | A | Basis for facade report types |
| `docs/standards/*`, `docs/IMPLEMENTATION_STATUS.md` | docs | A | Requirements inventory and crosswalk feed the rule catalogue |

### 3.6 Not migrated

PdfCraft route and vendor tree (section 2), `scripts/experiments/*.patch`,
`docs/assessments` and `docs/audits` as files (they stay readable in the
reference and are cited from new docs where relevant). The `strict.rs`
revision-diagnostic ideas are already covered by the owned `whole_file`.

## 4. Coupling to undo

These were found by tracing `use super::…` across `src/pdf/syntax/`:

1. **Rule types leak downward.** 25 evidence modules (annotations,
   colour, images, signatures, …) import `RuleOutcome`/`RuleResult` from
   `native_validation`. In the new layout that is a compile error.
2. **Cycles around `document_context`.** It depends on `resolver`, `catalog`,
   `page_tree` and `content_interpreter`, each of which depends back on it.
   The new `Document` sits below all of them.
3. **Document context owns verification state.** SFNT budget/cache and
   content-interpreter memory limits live in `document_context`. They move to
   `Verifier`.
4. **Parser-level PDF/A knowledge.** `whole_file` collects censuses shaped
   around specific PDF/A clauses. Physical inventory stays; censuses move up.
5. **Test hooks in production code.** Thread-local failure probes (`flate`,
   `resolver`, `whole_file`). Replace with budget-based fault injection.

## 5. Corpus diff harness

Purpose: prove the rewrite does not quietly lose capability.

Inputs: the veraPDF corpus already in `StrictPDF-reference/test-data`
(Isartor, TWG, PDF_A-3b, ISO 32000 sets, 16 MB) plus any real-world files.

Oracle options:

| Option | What it compares | Effort | Recommendation |
|---|---|---|---|
| A. Corpus file-name expectations | veraPDF test files encode pass/fail per rule in their names | Low | **Always on** |
| B. Frozen baseline from the old owned evaluator | Old native results exported once to JSON, then compared rule by rule | Medium: needs a throwaway *copy* of the reference with a small export test, since the evaluator is private | **Recommended**, one-off |
| C. veraPDF CLI as live oracle | Java dependency in CI | Medium/high | Optional, later |

Option B never touches the reference folder itself: copy, export, delete the
copy, commit only the JSON baseline.

Harness output per file and rule: `same`, `new-better` (was indeterminate,
now decided correctly), `regression` (was decided, now indeterminate or
different). CI fails on unexplained regressions.

Option A is `tools/conformance` (`STRICTPDF_VERAPDF_CORPUS=<veraPDF-corpus
checkout> cargo run --release -p conformance`). It reads the PDF_A-2b and
PDF_A-3b folders (998 files at the pinned corpus commit `bb75f4f`; the 3b
profile shares the 2b rules except clause 6.8) and gives each file a verdict:
`Caught` (a fail file fails a rule of its clause), `Clean` (a pass file with
nothing failed or undecided), or a deviation: `CaughtElsewhere`, `Missed`,
`FalseFailure`, `Undecided`. Test numbers in the names are not rule numbers,
so a fail file only has to fail some rule of its clause. Every deviation is
listed in `tools/conformance/expected.txt`, and the run fails when a verdict
differs from that list in either direction. Unlike option B this *is* an
oracle: a deviation is a bug until shown otherwise.

Getting the files: `git clone --depth 1 --filter=blob:none --sparse
https://github.com/veraPDF/veraPDF-corpus`, then `git sparse-checkout set
PDF_A-2b PDF_A-3b`.

## 6. Milestones

| # | Milestone | Done when | State |
|---|---|---|---|
| M0 | Workspace skeleton | Empty crates, `deny.toml`, layer check, CI green | done |
| M1 | Parser crate | Lexer, objects, classic + stream xref, object streams, incremental revisions, inventory; reference parser tests ported and passing | done (#1–#4, #7) |
| M2 | **Vertical slice** | `validate_pdfa3b` runs core → filters → parser → document → verification → pdfa → facade for 2–3 simple rules (file header §6.1.2, trailer ID §6.1.3, metadata presence §6.6.2.1); corpus harness runs end to end | done (#8, #9) |
| M3 | Document crate complete | Resolver, revisions, catalog, pages, resources, stream access | done (#8, #10–#12) |
| M4 | Verification, by fact family | One family at a time (metadata, output intents, fonts, colour, content, annotations, …), each paired with its PDF/A rules so every step yields real rule results | done (#13–#44) |
| M5 | Parity | Harness shows no regressions against baseline B across all 146 profile ids | done (#42); rule correctness against oracle A #45–#49 |
| M6 | Beyond parity | Remaining profile rules, linearization, then additional profiles | in progress: linearization done (#50) |

M1 status: delivered in PRs #1–#4 and #7. `build_inventory` accounts for every byte
of 291 of the 312 corpus files. The rest are genuinely malformed files, or
linearized and external-stream files, which are reported as inconclusive
(`SyntaxError::is_inconclusive`) until linearization lands in M6 (since #50: 300 of 310, see M6 status).

M2 status: the document layer the slice needs landed in PR #8 (open,
effective xref, resolution, trailer, Catalog). The slice itself is PR #9:
R-6.1.2-1, R-6.1.3-1 and R-6.6.2.1-1 run end to end, and `tools/corpus-diff`
compares every implemented rule with the 0.8 baseline (no regressions on
310 corpus files; R-6.6.2.1-1 is newly decided on 172 files, R-6.1.3-1 on 2).
The rest of the document crate (M3) followed in #10 to #12, and the
verification fact families with their rules (M4) in #13 to #44.

M5 status: all 146 rules are evaluated since #42, and `tools/corpus-diff`
reports no regressions against baseline B on 308 corpus files. The pdfa
milestone now measures correctness with oracle A (`tools/conformance`): at
introduction 916 of 998 PDF_A-2b/3b test files get the expected verdict, and
the 82 deviations are listed in `tools/conformance/expected.txt` as `open`
until each is fixed or explained. After #48, 954 files are as expected, 36
deviations are explained and 8 are open, all Undecided: 7 linearized
files (M6) and 1 output profile that is not valid Flate. The explained
ones include 4 files the parser stops on for problems no PDF/A rule
names; Jonny chose to keep the parser strict there (2026-12-15). After #49, 955 files
are as expected and the 7 open ones are all linearized (M6).

M6 status: linearized files are read since #50 (ISO 32000-1 Annex F). The
first-page section and the main section it links forward to form the first
revision; the first-page trailer is its trailer, which is what veraPDF
checks for R-6.1.3-1. `build_inventory` now accounts for every byte of 300
of the 310 corpus files (all 6 linearized ones included) and of the Isartor
manual (linearized, hybrid, object streams). The 4 linearized permission
files also needed object 0 to take generation 65535 when an xref stream's
generation field is one byte wide (it cannot hold 65535), as when the field
is absent. Conformance: 962 files as expected, 36 explained, none open.
Hint tables are not decoded: no rule reads them.

M2 deliberately comes right after a *minimal* M1: the slice may start before
object streams and linearization are ported, to test the interfaces early.

## 7. Decisions taken before code

All four were settled before M0: the workspace was created, the code lives
in the private `Juergen74/StrictPDF` repository, baseline B was exported
from a temporary copy of the reference (`tests/baseline/README.md`), and the
public API does not keep exact 0.8 compatibility (API_DESIGN §8).

Remaining M6 candidates: hint-table decoding (no PDF/A-3b rule reads it),
filters other than Flate, the three 0.8 supplementary checks not yet ported
(PDFA_RULE_NOTES §5), and further profiles such as PDF/A-2b or PDF/A-3u.
