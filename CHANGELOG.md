# Changelog

All notable changes to StrictPDF are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/); only the `strictpdf` facade crate
carries a stability promise.

## [1.1.0] - 2026-12-19

### Added

- `Validator::with_associated_files(true)` also returns the document's
  embedded files in the new `ValidationReport::associated_files`: per file
  its name (`/UF`, `/F`), description, MIME type, `/AFRelationship`,
  whether `/AF` (and the Catalog's own `/AF`) refers to it, its `/Params`
  and the decoded bytes. Off by default; the validation result is the same
  with and without it.
- The Factur-X family's XMP properties (`DocumentType`, `DocumentFileName`,
  `Version`, `ConformanceLevel`) of Factur-X, ZUGFeRD 1.0/2.x and Order-X,
  and `AssociatedFiles::factur_x_xml()` to pick the invoice XML.
- `Limits::associated_file_bytes` (default 64 MiB) caps the bytes returned;
  a larger file is listed as `FileContents::TooLarge`. Decoding stays within
  the run's work, decoded-bytes and retained-bytes budgets.

## [1.0.0] - 2026-12-15

First release of the rewrite. It shares no code with the 0.8 series.

### Added

- `strictpdf` facade: `validate_pdfa3b`, `Validator` with configurable
  `Limits`, and a report whose status is `Compliant`, `NonCompliant` or
  `Indeterminate`.
- PDF/A-3b (ISO 19005-3:2012) evaluation: all 146 rules of the veraPDF
  PDF/A-3B profile, following the ISO text where the two differ, plus seven
  supplementary checks for ISO requirements no profile rule covers.
- An owned PDF parser for classic and stream cross-reference tables, object
  streams, incremental updates and linearized files, with bounded work and
  memory for untrusted input.
- Stream decoders: Flate and LZW with predictors, ASCIIHex, ASCII85 and
  RunLength.
- Conformance harness on the veraPDF PDF_A-2b and PDF_A-3b test files:
  960 of 998 files get the expected verdict, the other 38 deviations are
  explained in `tools/conformance/expected.txt`.

[1.1.0]: https://github.com/Juergen74/StrictPDF/releases/tag/v1.1.0
[1.0.0]: https://github.com/Juergen74/StrictPDF/releases/tag/v1.0.0
