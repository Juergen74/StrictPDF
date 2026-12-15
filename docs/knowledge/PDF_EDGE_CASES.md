# PDF edge cases and malformed-input lessons

**Status:** harvested 2026-12-14 from `StrictPDF-reference` (0.8.192, commit
`881f475`): its adversarial audits, implementation guides, assessments and
about 2,800 owned-parser tests. Paths in *Source* point into that repository.
Each entry says what the input looks like, what the old code learned the
right answer is, and why. "Incomplete", "Invalid" and "Verified" are the
reference's three evidence states; in the new code they map to
`strictpdf-core::Completeness`.

Use this file as a checklist when writing a parser, document or verification
module: every case below once produced a wrong result in the reference, or was
deliberately pinned down by a regression test.

## 1. Lexing and object syntax (ISO 32000-1 §7.2–7.3)

| Case | Correct handling | Source |
|---|---|---|
| Two adjacent integers not followed by `R` | Two values, not a broken reference. Look ahead only commits when `R` is found. Only a caller with context knows a reference was meant. | `implementation/STRICT_PDF_GRAMMAR.md` |
| Real numbers `.5`, `4.`, `-.0` | Valid. Exponents, radix notation, a bare sign or bare dot are invalid. Keep the original spelling; never round to a machine float for comparisons. | same |
| Literal string with an unknown escape `\q` | Valid in PDF 1.7: the backslash is dropped. A backslash at EOF is an unterminated string. | same |
| Unescaped CR, LF or CRLF inside a literal string | Becomes a single LF in the decoded value. An escaped EOL is removed. | same |
| Octal escape with more than 8 bits (`\777`) | High-order overflow is discarded. | same |
| Hex string with odd digit count | ISO 32000-1 pads the final nibble with 0 (parse succeeds). PDF/A §6.1.6 then fails the file (R-6.1.6-1). Keep the raw digit count as evidence. | same; rule notes |
| Hex string with other characters | ISO 32000-1 §7.3.4.3 allows only digits and whitespace. The lexer skips other characters and counts them (`StringForm::Hex::non_hex`), as veraPDF does; PDF/A fails the file (R-6.1.6-2), and R-6.1.6-1 counts them towards parity. | ISO 32000-1 §7.3.4.3; veraPDF `BaseParser.readHexString` |
| Name `#` escape | Needs two hex digits. A decoded NUL is invalid. Escaped delimiters and non-UTF-8 bytes are kept. `/A#42` and `/AB` are the same key. | same |
| Empty name `/` | Valid name. | same |
| Name and string length limits (PDF/A §6.1.13) | Measure the **decoded** bytes, not the escaped spelling (TN0010 A005). | `standards/PDFA3B_STANDARDS_CROSSWALK.md` |
| Duplicate dictionary keys | Prohibited by §7.3.7, which gives no first-wins or last-wins rule. Keep every entry and its span; never pick one silently. Compare **decoded** key bytes, so escaped spellings collide. A duplicate whose value is `null` still counts. | `audits/CATALOG_ADVERSARIAL_AUDIT.md` |
| Indirect reference with object number 0 or a huge number | Object number must be positive, generation non-negative. Numbers beyond `u64` are a limit, not proof of invalid input. | `STRICT_PDF_GRAMMAR.md` |
| Oversized negative `/Count -18446744073709551616` | Check the sign **before** converting to a bounded integer. A negative sign is enough to prove the count invalid; overflow must not turn it into Incomplete. `-0` is zero. | `audits/PAGE_TREE_ADVERSARIAL_AUDIT.md` |

## 2. File ending, header and footer (§7.5.2, §7.5.5)

| Case | Correct handling | Source |
|---|---|---|
| Header not at byte 0, or garbage before it | Incomplete for the physical layer; R-6.1.2-1 fails for PDF/A. Corpus: `isartor-6-1-2-t01-fail-a.pdf`. | corpus classification |
| Binary comment shorter than four bytes, or bytes ≤ 127 | Read the bytes right after the header EOL; never scan ahead for a later comment. Fail at the first low byte with a 1-byte span. Truncated input is Indeterminate, not a fail. | `assessments/VERAPDF_RUNTIME_MODEL_ASSESSMENT.md` |
| Footer search | Read backwards from the real end within a bounded window (4 KiB). `%%EOF` must be on its own line, with `startxref` and the offset on the two lines before. Never search the whole file for a marker. | `implementation/STRICT_PDF_XREF.md` |
| `%%EOF`, `startxref` or `xref` text inside a stream, string or comment | Not an ending. Only the anchored final footer counts; inner markers are ignored by physical ownership. | `whole_file_tests.rs::final_eof_rule_ignores_markers_inside_owned_objects_and_comments` |
| Bytes after the final `%%EOF` | One EOL is fine. Two EOLs, a space, tab, NUL, form feed or junk fails R-6.1.3-3. veraPDF wraps at 256 bytes of tail (signed byte); do not copy that. | runtime assessment |
| Missing final `%%EOF` | Physical Incomplete (ending not established), not Invalid. Corpus: `isartor-6-1-3-t03-fail-a.pdf`. | corpus classification |
| A plausible tail inside unindexed binary data | Local parsing cannot rule it out. A single-section xref parse is never "structurally complete" on its own; only a whole-file walk that accounts for every byte can say so. | `STRICT_PDF_XREF.md` |

## 3. Classic xref tables (§7.5.4)

| Case | Correct handling | Source |
|---|---|---|
| Entry not exactly 20 bytes | Each entry is 10 digits, space, 5 digits, space, `n`/`f`, then exactly `SP LF`, `SP CR` or `CR LF`. Anything else is a malformed row. Corpus: `isartor-6-2-3-3-t03-fail-a.pdf`. | `STRICT_PDF_XREF.md` |
| Subsection header with two spaces, or trailing spaces | Malformed header. Corpus: `isartor-6-1-4-t01/t02-fail-a.pdf`. | corpus classification |
| Extra blank line, spaces or tab between `xref` and the subsection header | Fails R-6.1.4-2 (single EOL required). Keep the parse; report the first extra byte. | runtime assessment |
| Overlapping or duplicate subsections | Reject overlaps with checked arithmetic. Zero-entry subsection headers: unsupported, not invalid. | `STRICT_PDF_XREF.md` |
| Object 0 not free or generation ≠ 65535 | Invalid free entry. Corpus: TWG `A029-pdfa2-pass-b/d.pdf` (the "pass" name refers to another rule). | corpus classification |
| In-use generation 65535, or generation > 65535 | Rejected. | `STRICT_PDF_XREF.md` |
| Offset points to whitespace before `N G obj` | Invalid: the offset must hit the first byte of the object number. No searching nearby. Corpus: `isartor-6-1-8-t03-fail-a.pdf`. | corpus classification |
| Free-list pointer targets an in-use object | Was a **false Verified**. Each nonzero free pointer must target an explicit free entry: in-use or compressed target is Invalid, absent target (sparse xref) is Incomplete, 0 terminates. | `audits/EFFECTIVE_XREF_ADVERSARIAL_AUDIT.md` |
| `/Size` | Never use it to size an allocation. Check it against highest object number + 1 only for a single revision. | `STRICT_PDF_XREF.md` |
| Indirect `/Length` pointing forward (to an object after the stream) | Legal (§7.3.10 Example 3). Resolve only to a direct integer at its exact in-use offset, and keep it provisional until the sequential walk proves the length object lies outside and after the stream. This unblocked 121 corpus files. | `IMPLEMENTATION_STATUS.md` §Next |

## 4. Xref streams (§7.5.8)

| Case | Correct handling | Source |
|---|---|---|
| `/W` widths | Exactly three, each 0–8 bytes. A zero-width type field defaults to 1; zero-width fields 2 and 3 default to 0. | `implementation/XREF_STREAMS.md` |
| `/Index` | Non-empty start/count pairs, default `[0 Size]`. Order defines data order. Check overlap, overflow and the `/Size` bound before allocating. Empty ranges: unsupported. | same |
| Data length | Must equal entry count × total width exactly. | same |
| Unknown entry type (≥ 3) | Incomplete, never treated as an ordinary object. | same |
| Self entry | A self entry, when present, must be type 1 with the same number, generation and the `startxref` offset. Since #48 an absent one is accepted (ISO 32000-1 §7.5.8 does not ask for it; 26 veraPDF PDF_A-2b files have none), and `/Size` counts the stream's own number. A zero-width generation field gives object 0 generation 65535. | 0.8 required the entry |
| Entry spans for filtered streams | Decoded bytes have no file offset. Point the span at the whole encoded stream; never invent a per-entry file offset. | same |
| Ordinary (non-stream) object at `startxref` | Ambiguous ending: Incomplete. | same |

## 5. Object streams (§7.5.7)

| Case | Correct handling | Source |
|---|---|---|
| Header | Parse only inside `[0, /First)`: exactly `/N` pairs, first offset 0, offsets strictly increasing, numbers unique. Comments allowed but may not cross a member boundary. | `implementation/OBJECT_STREAMS.md` |
| Member parsing | Each member gets its own slice ending at the next offset; a member cannot consume the next one. One value per slice; a bare reference or a stream envelope is not a valid member. | `object_stream_tests.rs::sliced_members_cannot_consume_the_next_object` |
| Type 2 entry | Generation is always 0; the third field is an index, not a generation. Container must be an in-use type 1 object; index must hold the same object number. | same |
| Container missing from a sparse xref | Incomplete, **not** free. The old code wrongly said Invalid. | OBJECT_STREAMS audit |
| Stale reference with nonzero generation to a compressed object | Must be classified like any other stale reference (Incomplete at the attribute layer). The old code was inconsistent between direct and compressed targets. | `audits/INHERITED_PAGE_ATTRIBUTES_ADVERSARIAL_AUDIT.md` |
| Decoded-member diagnostics | Report the physical container plus a decoded-coordinate span, clearly labelled as such. | `OBJECT_STREAMS.md` |
| Budgets | Reserve decoded bytes and member counts **before** decoding. PNG predictors can need up to 2× the decoded limit in scratch; the old reservation (1×) was too small. | `audits/OBJECT_RESOLUTION_ADVERSARIAL_AUDIT.md` |
| Unselected members | Still syntax-checked; their reachability is not established. | `OBJECT_STREAMS.md` |

## 6. Flate and predictors (§7.4.4)

| Case | Correct handling | Source |
|---|---|---|
| Raw deflate, gzip, preset dictionary | Rejected: one zlib stream only. | `implementation/FLATE_DECODE.md` |
| Bad Adler-32 checksum | Invalid. PdfCraft's "strict" decoder accepted it, and Python's `zlib.decompress` accepts trailing garbage; do not use either as an oracle. | same; `assessments/PARSER_RELIABILITY.md` |
| Data after the zlib end (including a second zlib stream) | Rejected. | same |
| Filter `/Fl` abbreviation, single-element array | Supported. Empty or multi-filter arrays: handle every stage or report Incomplete; never decode part of a chain. | same |
| `DecodeParms` | Absent, null or dict. Unknown keys: Incomplete. Duplicate keys or wrong types: Invalid. Colors/Columns/BitsPerComponent only meaningful with Predictor > 1. | same |
| PNG predictors 10–15 | Every row has its own tag byte (0–4); the tag need not match the declared predictor. Incomplete rows are Invalid. | same |
| TIFF predictor 2 | Reference supported 8-bit components only; other depths Incomplete. | same |
| Zero-row / empty data with a predictor | Edge case fixed in new PR 1 (`308e160`). | new repo |

## 7. Incremental updates and revision chains (§7.5.6)

| Case | Correct handling | Source |
|---|---|---|
| `/Prev` | Visit exactly that offset; never search for another candidate. Links must strictly decrease. Bound by a visited set and a revision limit (256). | `implementation/INCREMENTAL_UPDATES.md` |
| Self-link, forward link, 2- and 3-revision cycles | Record during the walk; Invalid only after the source of the link is physically owned. Before that, Incomplete. | `audits/INCREMENTAL_UPDATES_ADVERSARIAL_AUDIT.md` |
| An xref-looking section inside stream data that overlaps another object | The old code called it Invalid before proving the bytes were owned. It must be Incomplete until ownership of the preceding gap is established. A genuinely owned duplicate xref stays Invalid. | same |
| Historical ending | Each historical section must be followed by its own `startxref`/offset/`%%EOF`. A malformed historical ending must never be replaced by the final one. | `whole_file_tests.rs::malformed_historical_ending_does_not_get_replaced_by_final_ending` |
| Earlier bad object, later revision fine | Earlier damage is never hidden by a later revision. | `whole_file_tests.rs::earlier_bad_object_is_not_hidden_by_later_revision` |
| Same object redefined in three revisions | Keep all physical copies with their revision; newer explicit entries win by object number, regardless of generation. Missing entries inherit; free entries hide older definitions. | `EFFECTIVE_XREF_ADVERSARIAL_AUDIT.md` |
| Mixed classic ↔ stream chains, hybrid `/XRefStm` | Unsupported in 0.8 (Incomplete). Hybrid files are common in the wild: plan for them. | `INCREMENTAL_UPDATES.md` |
| Combined work budget | Each phase fit its half-budget separately but the sum exceeded it (**false Verified** on resource policy). Sum estimates with checked arithmetic before parsing the next section. | incremental audit |
| Corrupted Flate in a historical xref stream | Incomplete, and never "fall forward" to a later revision. | `xref_stream_tests.rs::corrupted_historical_flate_does_not_fall_forward` |
| Selecting an earlier revision | An unverified *later* revision still blocks building any snapshot. | effective-xref audit |

## 8. Linearized files (Annex F)

| Case | Correct handling | Source |
|---|---|---|
| First-page xref with its own `startxref 0` / `%%EOF` | Two endings with distinct roles: the file-final `startxref` points to the first-page xref, whose `/Prev` points **forward** to the main xref. The "links strictly decrease" rule must have a linearization exception. Since #50: the exception holds only for the first structure after a linearization dictionary; its own footer must name 0 or itself, the main section must have no `/Prev`, and the two sections are one revision. | `assessments/TECHNOTE0010_LINEARIZATION_XREF_INVESTIGATION.md` |
| Main xref table marks objects free that the first-page `/XRefStm` holds | Isartor manual: hybrid first-page section, main table lists the compressed objects as free. Search in `/Prev` order (first-page table, its stream, then main), so the first-page entries win. | #50 |
| Main trailer without `/Root` | Annex F example: the main trailer may carry only `/Size`. Only the first-page trailer must have `/Root`; it is the revision's trailer. | #50 |
| `/T` one byte off | TechNote0010.pdf has `/T` one byte before the main xref object. Real producers get hint data wrong; QPDF warns on all six corpus linearized files. Treat hint/`/T` mismatches as findings, not parse failures. | same; corpus classification |
| Inherited page attributes in a linearized file | Annex F requires attributes to be explicit on pages. The old code made every inherited value Incomplete ("uncertain linearization applicability") because it could not decide linearization. Decide linearization first, cheaply. | corpus classification (TWG A002/A003) |

## 9. Trailer and document identity (§7.5.5, §14.4)

| Case | Correct handling | Source |
|---|---|---|
| `/ID [<01> <02>]` in the original revision | The two strings are equal when first written; the old code once said Verified (**false Verified**). | `audits/EFFECTIVE_TRAILER_ADVERSARIAL_AUDIT.md` |
| …but 169 of 288 corpus files have different IDs in revision 0 | The strict check then made the whole trailer Invalid and **blocked every downstream stage** on 59 % of the corpus. Record it as a finding and keep going. See DESIGN_RATIONALE §2.5. | corpus classification |
| ID introduced in a later update | Not subject to the first-write equality. Later changes of the first ID are invalid; changes of the second are expected. | trailer audit |
| Duplicate `/Root`, `/Size`, `/Encrypt`, … | Never used as trusted state. Expose a provisional `/Encrypt` only when exactly one key was seen. | same |
| ID array with one indirect element and one non-string direct element | The confirmed bad direct element is Invalid; do not mask it as Incomplete because of the indirect one. | same |
| Provenance of inherited trailer entries | Assign source revision at insertion time, so an early exit cannot return mislabelled entries. | same |
| Omitted `/Root` in a later trailer | §7.5.6 says added trailers carry prior entries; 0.8 treated omission as Incomplete. | catalog audit |

## 10. Catalog, page tree and inheritance (§7.7)

| Case | Correct handling | Source |
|---|---|---|
| `/Type` given as an indirect reference to `/Catalog` | Allowed (§7.3.10). Old code said Invalid (**false Invalid**). | `audits/CATALOG_ADVERSARIAL_AUDIT.md` |
| `/Pages` direct dictionary | Must be an indirect reference. | same |
| Wide `/Kids` after many keys | Index the `/Kids` entry once per node; rescanning was O(K×D). | page-tree audit |
| `/Kids` on a leaf Page | Not an edge; only follow `/Kids` on Pages nodes. | same |
| Empty Pages nodes, zero-page documents | Structurally fine with correct `/Count 0`; budgets must still charge a fixed unit so repeated calls cannot run free. | page-tree and page-attributes audits |
| Rectangles | Any two opposite corners; not necessarily lower-left first. Crop and other boxes are intersected with MediaBox for use, but the original value is kept. | `assessments/INHERITED_PAGE_ATTRIBUTES_ASSESSMENT.md` |
| Null value / reference to a missing object | Treated as absent (§7.3.9). Old code left this unresolved; decide it once in `document`. | same |
| Resources from an ancestor | PDF allows it, but PDF/A (TN0010 A003) requires *explicitly associated* Resources for named-resource checks (R-6.2.2-2). | crosswalk |

## 11. Resources, patterns, shadings

| Case | Correct handling | Source |
|---|---|---|
| Pattern/shading type vs container | Type 1 pattern must be a stream, type 2 a dictionary; shading types 4–7 streams, 1–3 dictionaries. Old code verified any container (**false Verified**). Missing, duplicate, wrong-type or out-of-range discriminator is Invalid; indirect discriminator needs resolution. | `audits/RESOURCE_ENTRIES_ADVERSARIAL_AUDIT.md` |
| Unreferenced named resources | Exempt from most PDF/A rules except low-level syntax (TN0010 A010). Setting a resource in the graphics state counts as use (A011). | crosswalk |
| DeviceGray soft-mask image | Allowed without device-independent colour (TN0010 A026). | crosswalk |
| q/Q nesting | Count per content stream; do not accumulate across nested Forms (TN0010 A004). | crosswalk |

## 12. Metadata (XMP) and embedded files

| Case | Correct handling | Source |
|---|---|---|
| UTF-16 XMP | Decodable, but conflicts with the profile's UTF-8 rule: report, don't reject the packet. Mismatched declared encoding: reject. | `assessments/METADATA_VALIDATION.md` |
| XML parser | DTDs disabled, node cap (100k). Parse failure or limit is uncertainty, never "property missing". | same |
| `rdf:about` absent | A blank node; do not assume it describes the document. | same |
| Duplicate identification properties with equal values | Still reported. | same |
| Several XMP packets (Catalog + Page) | veraPDF dedups properties across packets and misses violations; a Catalog-only control fails the same rule. Check every packet. | `assessments/PDF_A3B_METADATA_CROSS_PACKET_DEDUPLICATION.md` |
| XMP property values | Validate by type only; don't infer extra semantics from names (TN0010 A020). Missing `valueType`/`field` = empty array (A029). | crosswalk |
| Embedded files without a name-tree entry | `/AF`-only files are legal; don't require `/EmbeddedFiles`. Every embedded file spec must appear in at least one `/AF` array; the same spec may be in several (TN0010 A027). | `assessments/EMBEDDED_FILES_VALIDATION.md` |
| `/AF` owners | Can be on many object types, not only the Catalog. Direct file specs cannot be identified across paths; indirect ones are inspected once per reference. | same |

## 13. PDF version

| Case | Correct handling | Source |
|---|---|---|
| Catalog `/Version` lower than the header | §7.5.2 and Table 28 read differently; 0.8 recorded both and returned Incomplete for the effective version. Equal values and a later catalog value are unambiguous. | `assessments/EFFECTIVE_PDF_VERSION_ASSESSMENT.md` |
| PDF 2.0 header | Outside the PDF/A-3 profile (R-6.1.2-1 fails) but the parser should still read it so other rules can run. 0.8 stopped at the physical layer. | corpus classification |
| Extensions dictionary | Keep base version, extension declarations and feature support separate. | version assessment |

## 14. Encryption, external streams, limits

| Case | Correct handling | Source |
|---|---|---|
| `/Encrypt` present | R-6.1.3-2 fails. Read the trailer before any library strips it. Never "authenticate" with an empty password. | `PARSER_RELIABILITY.md` |
| Stream with `/F` (external data) | Unsupported for parsing; R-6.1.7.1-3 fails. Corpus: `isartor-6-1-7-t04-fail-a/b/c.pdf`. | corpus classification |
| `stream` followed by a space instead of EOL | Invalid stream boundary; the parse stops (`InvalidStreamEol`) and since #48 R-6.1.7.1-2 fails. Corpus: `isartor-6-1-7-t01-fail-a.pdf`. | same |
| Missing `endstream` at the declared length | Invalid; the parse stops. Since #48 the problem says why: white space without an EOL before `endstream` (`EndstreamEol`, R-6.1.7.1-2 fails), `endstream` elsewhere in the object (`StreamLength`, R-6.1.7.1-1 fails), or none before `endobj` (`MissingEndstream`, no rule). Corpus: `isartor-6-1-7-t02-fail-a.pdf`. | same |
| `xref` followed by white space before its EOL | The parse stops (`XrefKeywordEol`); since #48 R-6.1.4-2 fails. Corpus: veraPDF `6-1-4-t01-fail-a.pdf`. | veraPDF `xrefEOLMarkersComplyPDFA` |
| 4 MB file with ~40k objects | 0.8's work estimate (`in-use × input bytes`) hit its limit. Use linear estimates. Corpus: `isartor-6-1-12-t01-fail-a.pdf`. | same |
| Annotation `/F` ≥ 1024 | Proves a reserved bit is set (§12.5.3). Negative values: signed representation unresolved. | `IMPLEMENTATION_STATUS.md` |
