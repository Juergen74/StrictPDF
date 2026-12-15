# Test assets worth migrating

**Status:** inventory written 2026-12-14; reviewed 2026-12-15. Moved so
far: the curated set of §1.3 (33 files in `tests/corpus`, #6), the 0.8
baseline (`tests/baseline`), and the scenarios of the parser, document,
verification and rule tests, rewritten against the new APIs, mostly with
`tools/test-pdf` fixtures rather than ported file by file. Not ported: the
download script (§1.2); `tools/conformance` documents a sparse clone of the
veraPDF corpus instead (MIGRATION_PLAN §5). Source:
`StrictPDF-reference` 0.8.192 (commit `881f475`) and the local corpus on
Jonny's Mac (`StrictPDF-reference/test-data/verapdf-corpus`, git-ignored).

## 1. Corpus

### 1.1 What exists

| Collection | PDFs | Notes |
|---|---:|---|
| `PDF_A-3b` | 12 | All in `6.8 Embedded files` (t01, t02 pass/fail). The only files made for PDF/A-3b |
| `ISO 32000-1` | 5 | veraPDF suite files for 6.2.2, 6.2.3.2, 6.8.2.2, 6.8.3.3 |
| `ISO 32000-2` | 1 | PDF 2.0 (`6-1-3-t04-fail-b`) |
| `Isartor test files` | 205 | PDF/A-1b; names describe PDF/A-1 outcomes |
| `TWG test files` | 85 | Mixed PDF/A-1/2 TWG cases, incl. A002/A003/A029 |
| `linearize` | 4 | Isartor manual and veraPDF 6-5-1-t02, each plain and linearized; not in the upstream README table |
| **Total** | **312** | Matches `tests/baseline/native-0.8.192.jsonl` |

Provenance: veraPDF corpus commit `bb75f4f0073d9350dfd058c0162a367e6fadf25e`,
CC BY 4.0, downloaded 2026-11-10. The reference fetched it with
`scripts/download-verapdf-corpus.sh` (sparse checkout, pinned commit, file
count checks). The `linearize` folder was produced locally with
`scripts/adobe-linearize.sh`.

### 1.2 Recommendation

1. **Port the download script** to `scripts/` in the new repo, unchanged in
   spirit: pinned commit, selected folders, count check. Keep the corpus
   git-ignored and keep `STRICTPDF_CORPUS` pointing at it (the parser smoke
   test already uses that variable).
2. **Commit a small curated set** (CC BY 4.0 allows it with attribution) under
   `tests/corpus/` with a `NOTICE` entry, so CI can run real files without the
   download. Proposed set below: 33 files, about 0.8 MB. The 3.9 MB
   implementation-limits file is marked *opt-in* and stays out of git.
3. Leave the other ~280 files to the opt-in corpus run and the diff harness.

**Decided 2026-12-14 (Jonny):** option 2. The set is now committed under
`tests/corpus/`, with attribution in its README and the root `NOTICE`.

### 1.3 Proposed curated set

Paths are relative to the corpus root. "Expect" is what the new code should
establish, taken from the 0.8 physical classification and the edge-case notes,
not from the file name.

**Parser regressions (M1)**

| File | Expect | Why |
|---|---|---|
| `ISO 32000-1/veraPDF test suite 6-8-2-2-t01-fail-d.pdf` | Physical, trailer, page tree verified; one classic xref | 0.8's positive real-file baseline (3,381 bytes) |
| `Isartor…/6.1.2 File header/isartor-6-1-2-t01-fail-a.pdf` | Header not at byte 0 | Header placement |
| `Isartor…/6.1.3 File trailer/isartor-6-1-3-t03-fail-a.pdf` | Ending not established (missing `%%EOF`) | Footer |
| `Isartor…/6.1.3 File trailer/isartor-6-1-3-t04-fail-a.pdf` | Linearized; trailer does not lead to final `startxref` | Linearization exception (EDGE_CASES §8); parsed since #50 |
| `Isartor…/6.1.4 Cross reference trailer/isartor-6-1-4-t01-fail-a.pdf` | Malformed subsection header (two spaces) | Classic xref |
| `Isartor…/6.1.4 Cross reference trailer/isartor-6-1-4-t02-fail-a.pdf` | Malformed subsection header | Classic xref |
| `Isartor…/6.2.3.3 Uncalibrated colour spaces/isartor-6-2-3-3-t03-fail-a.pdf` | Bad 20-byte entry separators | Classic xref rows |
| `TWG test files/TWG test suite A029-pdfa2-pass-b.pdf` | Object 0 generation ≠ 65535 | Free entries |
| `Isartor…/6.1.7 Stream objects/isartor-6-1-7-t01-fail-a.pdf` | Invalid: space after `stream` | Stream boundary |
| `Isartor…/6.1.7 Stream objects/isartor-6-1-7-t02-fail-a.pdf` | Invalid: no `endstream` at declared length | Stream boundary |
| `Isartor…/6.1.7 Stream objects/isartor-6-1-7-t04-fail-a.pdf` | External stream data (`/F`) | Unsupported → R-6.1.7.1-3 |
| `Isartor…/6.1.8 Indirect objects/isartor-6-1-8-t03-fail-a.pdf` | Invalid: offset points to whitespace | Exact offsets |
| `Isartor…/6.1.12 Implementation Limits/isartor-6-1-12-t01-fail-a.pdf` | Verified within budget (3.9 MB, ~40k objects) | 0.8 hit its quadratic work limit; good performance check. *Opt-in only* (size) |
| `ISO 32000-2/veraPDF test suite 6-1-3-t04-fail-b.pdf` | Parses; R-6.1.2-1 fails (PDF 2.0) | Version handling |
| `linearize/veraPDF test suite 6-5-1-t02-pass-a-linearized.pdf` | Linearized, verified | Annex F positive case |
| `linearize/veraPDF test suite 6-5-1-t02-pass-a.pdf` | Plain counterpart | Pair with the above |

No real-file positive example of an ordinary incremental update or a
non-linearized xref-stream/object-stream file exists in this corpus (0.8 looked;
`REAL_PDF_REGRESSION_SET_ASSESSMENT.md`). The parser thread should generate
those with a tool such as QPDF (`--object-streams=generate`) and commit the
result with its command line, or keep using generated byte fixtures.

**Trailer and document (M2–M3)**

| File | Expect | Why |
|---|---|---|
| Two of the 169 files whose original `/ID` elements differ (pick small ones from the appendix of `PDF_CORPUS_CLASSIFICATION_2026-11-11.md`) | Finding on the trailer, later stages still run | DESIGN_RATIONALE §2.5 |
| `TWG test files/TWG test suite A002-pdfa2-fail-a.pdf` | Page resources inherited from an ancestor; R-6.2.2-2 case | Inheritance + TN0010 A003 |
| `TWG test files/TWG test suite A003-pdfa1-pass-a.pdf` | Same, other outcome | Same |

**PDF/A-3b rules (M2, M4)**

| File | Expect | Why |
|---|---|---|
| All 12 files in `PDF_A-3b/6.8 Embedded files/` | t02 pass a–g pass R-6.8-x; fail a–d and t01-fail-a fail the rule named | The only native PDF/A-3b fixtures; the attachment family's acceptance test |
| `ISO 32000-1/veraPDF test suite 6-8-3-3-t01-fail-a.pdf`, `-fail-b.pdf` | Fail the rule named | Associated files |

**Large reference documents**

- `docs/references/TechNote0010.pdf` (tracked in the reference, 260 KB):
  real linearized PDF 1.6 with two xref streams. Very useful for the parser,
  but it is a PDF Association publication: check its licence before
  committing; otherwise read it from the local path.
- `Isartor test files/doc/Isartor test suite manual.pdf`: hybrid
  (`/XRefStm`) plus object streams plus linearized. Keep in the opt-in run as
  the hardest real case.

## 2. Unit and regression tests

The reference has 73 test files with about 2,800 `#[test]` functions under
`src/pdf/syntax/`, none of which use PdfCraft except
`shadow_comparison_tests.rs`. Port the *scenarios and fixtures*; rewrite the
assertions against the new APIs. Counts are `#[test]` functions.

### 2.1 Parser thread, now (M1)

| File | Tests | Value |
|---|---:|---|
| `xref_stream_tests.rs` | 53 | `/W`/`/Index` defaults, self entry, predictors, revision chains, cycles, corrupted history, hybrid keys. Highest priority for the current PR |
| `object_stream_tests.rs` | 31 | Header bounds, sliced members, type 2 contradictions, sparse missing container, budgets |
| `whole_file_tests.rs` | 61 | Every byte owned, embedded xref/EOF markers, revision replacement, forward indirect lengths, unowned gaps |
| `parser_adversarial_tests.rs` | 7 | Deterministic sweep: 512 generated fragments, every truncation of 4 seed PDFs, 256 byte mutations. Port as the first fuzz-style test |
| `effective_xref_tests.rs` | 9 | Snapshot overlay, free-pointer targets (needed once revisions land) |
| `flate_tests.rs`, `src/pdf/filters/flate/tests.rs` | 5 + 6 | Check against what PR 1 already covers |
| `xref_tests.rs`, `structure_tests.rs`, `tests.rs`, `lexer_reservation_tests.rs` | 13 + 10 + 10 + 13 | Mostly covered by PRs 2–3; diff the scenarios |

### 2.2 Document model (M3)

`effective_trailer_tests.rs` (28), `effective_version_tests.rs` (13),
`extensions_tests.rs` (12), `resolver_tests.rs` (17),
`document_context_tests.rs` (23), `catalog_tests.rs` (22),
`page_tree_tests.rs` (24), `inherited_attributes_tests.rs` (16),
`page_attributes_tests.rs` + `_audit_tests.rs` (26), `page_boxes_tests.rs` (6),
`resource_entries_tests.rs` (20), `resource_model_tests.rs` + `_audit_tests.rs`
(31), `stream_evidence_tests.rs` (42), `revision_validation_environment_tests.rs` (7).
The `*_audit_tests.rs` files hold the adversarial regressions behind the
audit findings in PDF_EDGE_CASES; port those first.

### 2.3 Verification families (M4)

| Family | Files (tests) |
|---|---|
| Fonts | `sfnt_tests.rs` (70), `pdf_cmap_tests.rs` (13), `cid_limit_tests.rs` (17), `font_tests.rs` (5) |
| Colour | `colorspace_*_tests.rs` (35), `devicen_tests.rs` (17), `icc_based_colorspace_tests.rs` (33), `output_intents_tests.rs` (17) |
| Functions | `function_*_tests.rs` (134) |
| Graphics state | `extgstate_tests.rs` (15), `halftone_transfer_function_tests.rs` (7), `graphics_nesting_tests.rs` (66) |
| Content and images | `content_tests.rs` (15), `image_alternates_tests.rs` (50), `jpx_channels_tests.rs` (21), `inline_image_filter_tests.rs` (10) |
| Metadata | `historical_metadata_tests.rs` (80) |
| Interactive | `annotations_tests.rs` (49), `actions_tests.rs` (16), `action_graph_tests.rs` (18), `outline_*_tests.rs` (28), `interactive_forms_tests.rs` (15) |
| Security | `signature_references_tests.rs` (16), `permissions_tests.rs` (8) |
| Physical censuses | `filter_declaration_tests.rs` (69), `object_limits_tests.rs` (39) |
| Linearization (M6) | `linearization_*_tests.rs`, `linearized_history_probe_tests.rs` (57) |

### 2.4 PDF/A rules

`native_validation_tests.rs` (424), `native_document_validation_tests.rs` (161)
and `native_font_validation_tests.rs` (268) hold the per-rule expectations.
Port them rule by rule as each rule is implemented; they mix evidence and
rule assertions, so split them along the verification/pdfa line.

### 2.5 Do not migrate

- `shadow_comparison_tests.rs`: PdfCraft comparison.
- `tests/basic_tests.rs`, `tests/parser_reliability.rs`: assert
  `pdfcraft.pdfa.*` ids. `tests/metadata_tests.rs` and
  `tests/attachments_tests.rs`: go through the PdfCraft route; re-express
  their scenarios in the metadata and attachment families.
- Ignored `generate_*_samples` / `observe_*` tests: one-off research tools
  for veraPDF runtime comparisons.
- `retained_budget_*_tests.rs`: tied to 0.8's budget design; the corpus run
  they contain is replaced by the parser corpus smoke test and the diff
  harness.

## 3. External oracles used by 0.8

- **QPDF 12.4.2** `--check`, `--show-xref`, `--show-linearization`: a second
  opinion on structure, not an oracle.
- **veraPDF Greenfield 1.30.3** CLI with the pinned profile: runtime
  comparisons; fixtures and their SHA-256 are listed in the reference's
  `VERAPDF_RUNTIME_MODEL_ASSESSMENT.md`. Those synthetic fixtures (header,
  EOF tail, xref EOL variants) are small and worth regenerating as byte
  fixtures for R-6.1.2-2, R-6.1.3-3 and R-6.1.4-2.
