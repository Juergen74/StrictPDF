# Curated real-PDF corpus

The default `cargo test` run reads 33 real PDFs from `tests/corpus`. That
folder is git-ignored: `tools/fetch-test-corpus.sh` fills it and checks every
file against `SHA256SUMS` in this folder.

- 31 files come unchanged from the veraPDF corpus at the pinned commit. The
  script copies them from the sparse checkout that
  `tools/conformance/fetch-corpus.sh` keeps (default
  `~/corpus/veraPDF-corpus`).
- The 2 files in `linearize/` stay in the repository, here, because one is
  a local derivative that upstream does not have, and the parser tests
  embed both with `include_bytes!`. The script copies them to
  `tests/corpus/linearize`.

The full corpus (312 files) is used the same way, outside the repository:
the opt-in tests read it from `STRICTPDF_CORPUS`.

## Source and licence

- **Source:** <https://github.com/veraPDF/veraPDF-corpus>, commit
  `bb75f4f0073d9350dfd058c0162a367e6fadf25e` (downloaded 2026-11-10).
- **Licence:** Creative Commons Attribution 4.0 International (CC BY 4.0),
  <https://creativecommons.org/licenses/by/4.0/>.
- **Attribution:** veraPDF Corpus contributors, "veraPDF Corpus",
  <https://github.com/veraPDF/veraPDF-corpus>, licensed under CC BY 4.0.
- **Changes:** none to the bytes or file names, and the upstream folder
  layout is kept. The exception is `linearize/`, a folder made by the
  reference project. It holds `veraPDF test suite 6-5-1-t02-pass-a.pdf`,
  an unchanged copy of upstream
  `PDF_A-2b/6.5 Action/6.5.1 General/veraPDF test suite 6-5-1-t02-pass-a.pdf`,
  and `…-linearized.pdf`, a derivative of it that was linearized with Adobe PDF
  Services (`scripts/adobe-linearize.sh` in the reference). The derivative is
  shared under the same licence.

These files are under CC BY 4.0, not under this project's MIT licence. See
the root `NOTICE`.

## Files and expected results

The upstream `pass`/`fail` in a name only applies to the one rule the name
points to, often in PDF/A-1 or PDF/A-2. Isartor files are PDF/A-1b. The
"Expect" column says what StrictPDF should find, based on the 0.8 parser
classification and `docs/knowledge/PDF_EDGE_CASES.md`. It is not taken from
the file name. The full SHA-256 hashes are in `SHA256SUMS`; paths are relative to
`tests/corpus`.

| File | Bytes | Expect | SHA-256 |
|---|---:|---|---|
| `ISO 32000-1/veraPDF test suite 6-8-2-2-t01-fail-d.pdf` | 3,381 | Positive parser baseline: physical layout, trailer and page tree verified; one classic xref | `2abb9929f1797483…` |
| `ISO 32000-1/veraPDF test suite 6-8-3-3-t01-fail-a.pdf` | 9,709 | Fails the associated-files rule its name points to; original `/ID` elements differ | `b19edaa377e6a824…` |
| `ISO 32000-1/veraPDF test suite 6-8-3-3-t01-fail-b.pdf` | 10,301 | Same family as above | `77c9327439148014…` |
| `ISO 32000-2/veraPDF test suite 6-1-3-t04-fail-b.pdf` | 3,182 | PDF 2.0 header: parses, R-6.1.2-1 fails | `08ec23ebcc0598f1…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.10 Filters/isartor-6-1-10-t01-fail-a.pdf` | 9,264 | Original `/ID` elements differ: report it, keep later stages running | `399155ebc3e9ad17…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.10 Filters/isartor-6-1-10-t01-fail-b.pdf` | 9,137 | Same | `fc0a1efc1a75d08e…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.2 File header/isartor-6-1-2-t01-fail-a.pdf` | 2,536 | Header not at byte 0 | `dc1584f04f81d1d6…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.3 File trailer/isartor-6-1-3-t03-fail-a.pdf` | 2,522 | Missing final `%%EOF`: ending not established | `d0210a7cb261768c…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.3 File trailer/isartor-6-1-3-t04-fail-a.pdf` | 3,261 | Linearized: the file-final `startxref` names the first-page section, which links forward to the main one; parsed as one revision since #50 | `e6b6589ac871e9a1…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.4 Cross reference trailer/isartor-6-1-4-t01-fail-a.pdf` | 2,541 | Malformed xref subsection header (two spaces) | `9e246e8d7fc54a1d…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.4 Cross reference trailer/isartor-6-1-4-t02-fail-a.pdf` | 2,545 | Malformed xref subsection header | `b055e96a48a9d9f9…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.7 Stream objects/isartor-6-1-7-t01-fail-a.pdf` | 2,521 | Invalid: space after `stream` instead of EOL | `37d278f274afcf61…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.7 Stream objects/isartor-6-1-7-t02-fail-a.pdf` | 2,504 | Invalid: no `endstream` at the declared length | `6b96a2e399c28790…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.7 Stream objects/isartor-6-1-7-t04-fail-a.pdf` | 2,745 | External stream data (`/F`): R-6.1.7.1-3 fails | `6432e7e51c9931e0…` |
| `Isartor test files/PDFA-1b/6.1 File structure/6.1.8 Indirect objects/isartor-6-1-8-t03-fail-a.pdf` | 2,509 | Invalid: xref offset points to whitespace before the object | `dd262bb6f4140592…` |
| `Isartor test files/PDFA-1b/6.2 Graphics/6.2.3 Colour spaces/6.2.3.3 Uncalibrated colour spaces/isartor-6-2-3-3-t03-fail-a.pdf` | 2,704 | Bad separators in a 20-byte xref entry | `ca6dfec3b1bc5f6d…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t01-fail-a.pdf` | 4,945 | PDF/A-3b §6.8: should fail the rule its name points to | `a9d78484a1e49452…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-fail-a.pdf` | 4,987 | PDF/A-3b §6.8: should fail the rule its name points to | `0dc9b74e825a5042…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-fail-b.pdf` | 71,238 | PDF/A-3b §6.8: should fail the rule its name points to | `7aedfaa20aae61ff…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-fail-c.pdf` | 164,666 | PDF/A-3b §6.8: should fail the rule its name points to | `f66489091d31baf7…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-fail-d.pdf` | 13,988 | PDF/A-3b §6.8: should fail the rule its name points to | `45bf32985c5ec582…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-a.pdf` | 4,976 | PDF/A-3b §6.8: should pass the rule its name points to | `5b8fdee7090f0a0f…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-b.pdf` | 71,251 | PDF/A-3b §6.8: should pass the rule its name points to | `a30ffd89591ff9fc…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-c.pdf` | 164,656 | PDF/A-3b §6.8: should pass the rule its name points to | `55c7cf316f78726f…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-d.pdf` | 13,978 | PDF/A-3b §6.8: should pass the rule its name points to | `962de45519e5572f…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-e.pdf` | 26,052 | PDF/A-3b §6.8: should pass the rule its name points to | `0d5ec648a2b3f9ac…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-f.pdf` | 71,274 | PDF/A-3b §6.8: should pass the rule its name points to | `b51456c71447b447…` |
| `PDF_A-3b/6.8 Embedded files/veraPDF test suite 6-8-t02-pass-g.pdf` | 7,804 | PDF/A-3b §6.8: should pass the rule its name points to | `8cb6da4ee8c248d9…` |
| `TWG test files/TWG test suite A002-pdfa2-fail-a.pdf` | 4,017 | Page resources inherited from an ancestor (R-6.2.2-2, TN0010 A003) | `42aa37c843686c6a…` |
| `TWG test files/TWG test suite A003-pdfa1-pass-a.pdf` | 3,076 | Same inheritance shape | `09ae467b693492ca…` |
| `TWG test files/TWG test suite A029-pdfa2-pass-b.pdf` | 7,359 | Object 0 generation is not 65535 (the name refers to another rule) | `2e8e20e7859cb76e…` |
| `linearize/veraPDF test suite 6-5-1-t02-pass-a-linearized.pdf` | 12,811 | Linearized counterpart of the next file (made locally with `adobe-linearize.sh`) | `e27fc6597c41b968…` |
| `linearize/veraPDF test suite 6-5-1-t02-pass-a.pdf` | 10,227 | Plain, non-linearized | `68359ba672f95de5…` |

The 3.9 MB `isartor-6-1-12-t01-fail-a.pdf` (about 40k objects) is a useful
performance check. It stays in the opt-in run to keep the default tests fast.
