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
5. ISO and ICC reference texts are licensed material. They live only in
   `StrictPDF-reference/docs/references` (git-ignored there): ISO 19005-3,
   ISO 32000-1 and -2, TechNote 0010, the XMP specification and ICC.1.
   Never copy or quote them into this repository; cite clause numbers.

## 2. PdfCraft: what was left behind

The 0.8 public API ran entirely on PdfCraft (vendored `pdfcraft-*` crates
plus `pdfcraft-filters` from git); the owned parser under
`src/pdf/syntax/` sat beside it, private and unconnected. None of the
PdfCraft route was migrated: not the tolerant reader, not its checks, not
the shadow comparison tests. Its metadata and attachment checks were
re-expressed on the owned stack. `deny.toml` bans `pdfcraft*` so it cannot
come back (ARCHITECTURE §6). The ledger's "Dropped" section lists each
piece.

## 3. Capability map

The per-capability map from 0.8 modules to new crates, with state and PR,
is [knowledge/CAPABILITY_LEDGER.md](knowledge/CAPABILITY_LEDGER.md).

## 4. Coupling undone

0.8 leaked rule types into 25 evidence modules, had cycles around
`document_context`, kept verification state (SFNT cache, interpreter
limits) in the document context, shaped parser censuses around PDF/A
clauses, and used thread-local failure probes in production code. The
rewrite removed all five: rule types exist only in pdfa (the layer check
and `deny.toml` enforce it), `Document` is thin and below everything that
uses it, caches live in `Verifier`, censuses are verification facts, and
fault injection goes through budgets.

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

Getting the files: `tools/conformance/fetch-corpus.sh [DIR]` makes a sparse,
blob-less clone at the pinned commit (about 60 MB) and prints its path. Both
harnesses run nightly on the self-hosted runner (CI_RUNNER.md).

Other tools 0.8 used for a second opinion, not as oracles: QPDF
(`--check`, `--show-xref`, `--show-linearization`) and the veraPDF CLI
(Greenfield 1.30.3) with the pinned profile. The reference's
`docs/assessments/VERAPDF_RUNTIME_MODEL_ASSESSMENT.md` lists its veraPDF
runtime fixtures and their hashes.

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
names; the maintainer chose to keep the parser strict there (2026-12-15). After #49, 955 files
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

ISO 19005-3 review (2026-12-15): all 146 rules read against the clause
text. Ten rules now follow the standard where the veraPDF profile
differs (PDFA_RULE_NOTES §7); one of them, R-6.2.11.3.1-1, changes two
corpus verdicts. Conformance: 960 as expected, 38 explained, none open.

M2 deliberately comes right after a *minimal* M1: the slice may start before
object streams and linearization are ported, to test the interfaces early.

## 7. Decisions taken before code

All four were settled before M0: the workspace was created, the code lives
in the private `Juergen74/StrictPDF` repository, baseline B was exported
from a temporary copy of the reference (`tests/baseline/README.md`), and the
public API does not keep exact 0.8 compatibility (API_DESIGN §8).

Since then: the facade API reviewed for 1.0 (#64, #65), the general
filters and inline-image data ends (#66, #68; only inline `CCITTFaxDecode`
stays Unsupported), and six supplementary checks for the ISO requirements
no profile rule tests (#67).

Remaining M6 candidates: hint-table decoding (no PDF/A-3b rule reads it),
inline `CCITTFaxDecode` data ends, the two 0.8 supplementary checks not yet
ported (PDFA_RULE_NOTES §5), further profiles such as PDF/A-2b or
PDF/A-3u, and whether to publish the inner crates.
