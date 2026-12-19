# StrictPDF

Strict, conservative PDF/A validation in Rust, built on an independently owned
PDF parser. PDF/A-3b (ISO 19005-3:2012) is the first target profile.

**Status:** all 146 rules of the pinned veraPDF PDF/A-3B profile are
evaluated, and linearized files are read. On the veraPDF PDF_A-2b and
PDF_A-3b test files (998 files), 960 get the expected verdict and the other
38 are explained deviations (`tools/conformance/expected.txt`). Where the
profile and ISO 19005-3 disagree, the rules follow the standard
(`docs/knowledge/PDFA_RULE_NOTES.md` §7), and seven supplementary checks
cover ISO requirements no profile rule tests (§5 there). A file is
`Compliant` only when parsing is complete and every rule passed or does not
apply; a `NonCompliant` result is always backed by a confirmed violation.
Version 1.0.0. The crates are not published on crates.io; use the
repository as a git dependency (see below).

## Project status and support

StrictPDF is a personal project, shared as-is under the MIT License, without
warranty and without any promise of support, maintenance or fitness for a
particular purpose. Issues and pull requests are welcome, but may not get an
answer. A `Compliant` verdict is the result of the checks described here; it
is not a certification.

## Using it

```toml
[dependencies]
strictpdf = { git = "https://github.com/Juergen74/StrictPDF", tag = "v1.1.0" }
```

Only the `strictpdf` facade has a stability promise; the inner crates may
change in any release.

## Layout

| Crate | Responsibility |
|---|---|
| `strictpdf-core` | Shared primitives: object refs, spans, revisions, budgets |
| `strictpdf-filters` | Bounded stream decoders (Flate and LZW with predictors, ASCIIHex, ASCII85, RunLength) |
| `strictpdf-parser` | Bytes to syntax and physical file structure, incremental and linearized |
| `strictpdf-document` | Resolved, revision-bound document model |
| `strictpdf-verification` | Profile-neutral evidence engine |
| `strictpdf-pdfa` | ISO 19005 rule evaluation |
| `strictpdf` | Public facade: the only API with a stability promise |

Each crate may depend only on crates above it in this table. This is checked
by `cargo run -p layer-check` and by `cargo deny check`. The facade owns
every type it exposes (report, `Limits`, `Reason`, locations), so the inner
crates can change freely ([API design §8](docs/API_DESIGN.md)).

```rust
let report = strictpdf::validate_pdfa3b(&std::fs::read("file.pdf")?);
println!("{}", report.status); // Compliant, NonCompliant or Indeterminate
for finding in &report.findings {
    println!("{finding}");
}

// Tighter limits for untrusted input:
let validator = strictpdf::Validator::pdfa3b()
    .with_limits(strictpdf::Limits::default().with_work(64 << 20));

// The embedded Factur-X / ZUGFeRD XML, read in the same run:
let report = strictpdf::Validator::pdfa3b()
    .with_associated_files(true)
    .validate(&bytes);
if let Some(xml) = report
    .associated_files
    .as_ref()
    .and_then(|files| files.factur_x_xml())
    .and_then(|file| file.data())
{
    // hand `xml` to an XML validator
}
```

## Tools

| Tool | Purpose |
|---|---|
| `tools/conformance` | Verdict per file on the veraPDF PDF_A-2b/3b test files; fails on any deviation not listed in `expected.txt` |
| `tools/corpus-diff` | Rule-by-rule comparison with the frozen 0.8.192 results (`tests/baseline`) |
| `tools/layer-check` | Asserts the crate dependency edges |
| `tools/test-pdf` | Builds small PDFs for tests |

## Docs

- [Architecture](docs/ARCHITECTURE.md)
- [API design](docs/API_DESIGN.md)
- [Migration plan and milestones](docs/MIGRATION_PLAN.md)
- [Changelog](CHANGELOG.md)
- [Knowledge from 0.8](docs/knowledge/README.md), including the
  [capability ledger](docs/knowledge/CAPABILITY_LEDGER.md) and the
  [per-rule notes](docs/knowledge/PDFA_RULE_NOTES.md)
- [Curated test corpus](tests/curated/README.md) and
  [0.8 baseline](tests/baseline/README.md)

## Development

The default tests read 33 curated veraPDF files from `tests/corpus`, which is
not in the repository. Fetch them once after cloning (about 60 MB, a sparse
checkout of the veraPDF corpus at the pinned commit, kept in
`~/corpus/veraPDF-corpus`):

```sh
tools/fetch-test-corpus.sh
```

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p layer-check
cargo deny check
```

Conformance run (needs the veraPDF corpus at the pinned commit, see
[MIGRATION_PLAN §5](docs/MIGRATION_PLAN.md); the script fetches it):

```sh
STRICTPDF_VERAPDF_CORPUS=$(tools/conformance/fetch-corpus.sh) cargo run --release -p conformance
```

CI runs on GitHub-hosted Linux (MSRV and stable) and Windows runners; the
conformance and corpus-diff harnesses run every night on the full corpus.

Minimum supported Rust version: 1.95.

## License

StrictPDF is MIT-licensed (`LICENSE`). Two third-party parts keep their own
licences; `NOTICE` lists them with their full terms:

- `strictpdf-verification` compiles in the Adobe Glyph List 2.0
  (BSD 3-Clause), so its licence is `MIT AND BSD-3-Clause`. A binary
  distribution of StrictPDF must pass on that notice.
- The two test PDFs in `tests/curated/linearize` (and `tests/corpus` once
  fetched) come from the veraPDF Corpus, CC BY 4.0. They are test data only.

Rule identifiers such as `R-6.1.2-1` refer to the veraPDF PDF/A-3B validation
profile (CC BY 4.0). The ISO standards are cited by clause number only; their
text is not part of this repository.
