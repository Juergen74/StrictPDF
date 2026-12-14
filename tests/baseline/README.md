# Comparison baseline from StrictPDF 0.8.192

`native-0.8.192.jsonl` holds the results of the old owned native PDF/A-3b
evaluator (`evaluate_pdfa3b_subset`, default `XrefLimits`) on every PDF in the
veraPDF corpus kept in `StrictPDF-reference/test-data/verapdf-corpus`
(312 files). One JSON object per file: aggregate outcome and every rule
result (`id`, `outcome`, `object`, `reason`).

It is **not** a correctness oracle. It records what the old implementation
decided, so the corpus diff harness can flag regressions: a rule that used to
be decided and now is not, or is decided differently.

Summary at export time (2026-12-14, reference commit `881f475`):

- 0 panics; aggregate `Incomplete` 166, `InvalidUnderEvaluatedRules` 146
- rule results: Passed 4932, Failed 229, NotApplicable 3391,
  Indeterminate 21489, Unsupported 596; 98 distinct rule ids

How it was produced: a temporary copy of the reference (never the reference
folder itself) got the test module in `export_from_reference.rs.txt`, added as
`#[cfg(test)] mod baseline_export_tests;` in `src/pdf/syntax/mod.rs`, then:

```sh
BASELINE_CORPUS=<corpus dir> BASELINE_OUT=native-0.8.192.jsonl \
  cargo test --release --lib export_native_baseline -- --ignored
```

The copy was discarded afterwards. Paths are relative to the corpus root.
