# StrictPDF

Strict, conservative PDF/A validation in Rust, built on an independently owned
PDF parser. PDF/A-3b (ISO 19005-3:2012) is the first target profile.

**Status:** all 146 rules of the pinned veraPDF PDF/A-3B profile are
evaluated, and linearized files are read. On the veraPDF PDF_A-2b and
PDF_A-3b test files (998 files), 960 get the expected verdict and the other
38 are explained deviations (`tools/conformance/expected.txt`). Where the
profile and ISO 19005-3 disagree, the rules follow the standard
(`docs/knowledge/PDFA_RULE_NOTES.md` §7). A file is
`Compliant` only when parsing is complete and every rule passed or does not
apply; a `NonCompliant` result is always backed by a confirmed violation.
Version 0.1.0, not published.

## Layout

| Crate | Responsibility |
|---|---|
| `strictpdf-core` | Shared primitives: object refs, spans, revisions, budgets |
| `strictpdf-filters` | Bounded stream decoders (Flate and LZW with predictors, ASCIIHex, ASCII85, RunLength) |
| `strictpdf-parser` | Bytes to syntax and physical file structure, incremental and linearized |
| `strictpdf-document` | Resolved, revision-bound document model |
| `strictpdf-verification` | Profile-neutral evidence engine |
| `strictpdf-pdfa` | ISO 19005 rule evaluation |
| `strictpdf` | Public facade |

Each crate may depend only on crates above it in this table. This is checked
by `cargo run -p layer-check` and by `cargo deny check`.

```rust
let report = strictpdf::validate_pdfa3b(&std::fs::read("file.pdf")?);
println!("{:?}", report.status); // Compliant, NonCompliant or Indeterminate
```

## Tools

| Tool | Purpose |
|---|---|
| `tools/conformance` | Verdict per file on the veraPDF PDF_A-2b/3b test files; fails on any deviation not listed in `expected.txt` |
| `tools/corpus-diff` | Rule-by-rule comparison with the frozen 0.8.192 results (`tests/baseline`) |
| `tools/layer-check` | Asserts the crate dependency edges |
| `tools/test-pdf` | Builds small PDFs for tests |
| `tools/ci-runner` | Container image for the self-hosted CI runner |

## Docs

- [Architecture](docs/ARCHITECTURE.md)
- [API design](docs/API_DESIGN.md)
- [Migration plan and milestones](docs/MIGRATION_PLAN.md)
- [Self-hosted CI runner](docs/CI_RUNNER.md)
- [Knowledge from 0.8](docs/knowledge/README.md), including the
  [capability ledger](docs/knowledge/CAPABILITY_LEDGER.md) and the
  [per-rule notes](docs/knowledge/PDFA_RULE_NOTES.md)
- [Curated test corpus](tests/corpus/README.md) and
  [0.8 baseline](tests/baseline/README.md)

## Development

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

CI runs the Linux jobs on a self-hosted runner and Windows weekly; the
conformance and corpus-diff harnesses run there every night on the full
corpus. See [CI_RUNNER.md](docs/CI_RUNNER.md).

Minimum supported Rust version: 1.95.

## License

MIT. The PDFs in `tests/corpus` are CC BY 4.0; see `NOTICE`.
