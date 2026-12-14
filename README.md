# StrictPDF

Strict, conservative PDF/A validation in Rust, built on an independently owned
PDF parser. PDF/A-3b (ISO 19005-3:2012) is the first target profile.

**Status:** workspace skeleton (milestone M0). Nothing is implemented yet, and
no validation result produced by this code should be relied on.

## Layout

| Crate | Responsibility |
|---|---|
| `strictpdf-core` | Shared primitives: object refs, spans, revisions, budgets |
| `strictpdf-filters` | Bounded stream decoders |
| `strictpdf-parser` | Bytes to syntax and physical file structure |
| `strictpdf-document` | Resolved, revision-bound document model |
| `strictpdf-verification` | Profile-neutral evidence engine |
| `strictpdf-pdfa` | ISO 19005 rule evaluation |
| `strictpdf` | Public facade |

Each crate may depend only on crates above it in this table. This is checked
by `cargo run -p layer-check` and by `cargo deny check`.

## Docs

- [Architecture](docs/ARCHITECTURE.md)
- [API design](docs/API_DESIGN.md)
- [Migration plan](docs/MIGRATION_PLAN.md)

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p layer-check
cargo deny check
```

Minimum supported Rust version: 1.95.

## License

MIT
