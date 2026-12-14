# Knowledge harvested from StrictPDF 0.8

The old implementation (`Juergen74/StrictPDF-reference`, 0.8.192, commit
`881f475`) is frozen and read-only. Its code is not migrated file by file, but
it holds about 3 MB of research notes, 11 adversarial audits and about 2,800
tests that encode hard-won lessons. These files distil that material so the
rewrite does not have to rediscover it.

| File | Read it when |
|---|---|
| [PDF_EDGE_CASES.md](PDF_EDGE_CASES.md) | Writing or reviewing parser, document or verification code: malformed inputs and the answer 0.8 learned is right |
| [DESIGN_RATIONALE.md](DESIGN_RATIONALE.md) | Making a design choice: principles to keep, mistakes not to repeat, standards decisions already taken |
| [PDFA_RULE_NOTES.md](PDFA_RULE_NOTES.md) | Implementing a PDF/A-3b rule: all 146 profile rules with evidence needed, 0.8 coverage and limits, veraPDF behaviour, TN0010 |
| [CAPABILITY_LEDGER.md](CAPABILITY_LEDGER.md) | Planning or finishing work: every 0.8 capability as ported, rewritten, in progress, pending or dropped, with its PR |
| [TEST_ASSET_MIGRATION.md](TEST_ASSET_MIGRATION.md) | Adding tests: which corpus files and which 0.8 test files to bring over, and when |

Conventions:

- Paths like `audits/…` or `assessments/…` mean `docs/…` in the reference;
  bare module names like `whole_file` mean `src/pdf/syntax/whole_file.rs`.
- The reference's long-form documents are cited, not copied. Licensed ISO and
  ICC texts stay out of this repository.
- When a capability changes state, update its ledger row in the same PR.
- When a rule is implemented, update its row in PDFA_RULE_NOTES §4 with the
  new status and any decision that differs from 0.8.
