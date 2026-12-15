# PDF/A-3b rule notes

**Status:** harvested 2026-12-14 from `StrictPDF-reference` (0.8.192, commit
`881f475`), mainly `docs/standards/PDFA3B_STANDARDS_CROSSWALK.md`,
`docs/IMPLEMENTATION_STATUS.md` §C and
`docs/assessments/VERAPDF_RUNTIME_MODEL_ASSESSMENT.md`. The table in §4 was
generated from those two files and then checked by hand; the long-form
analysis per rule stays in the reference (`docs/standards/VERAPDF_MODEL_MAPPING.md`,
338 KB) and is linked rather than copied.

Rule ids are those of the pinned profile:
[veraPDF-validation-profiles `fc5a92f2`, PDFA-3B.xml](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml)
(146 unique ids). The profile is a reference, not the standard: where it and
ISO 19005-3 disagree, the notes say so.

## 1. How to read the table

- **Profile condition**: short paraphrase of the profile test.
- **Evidence the check needs**: the veraPDF model object the rule targets,
  plus the kind of evidence a StrictPDF verification fact must supply.
  The codes come from the crosswalk:

  | Code | Evidence | Why it is hard |
  |---|---|---|
  | syntax/structure | raw bytes, tokens, xref and revision layout | PDF/A limits differ from base PDF; needs revision-aware physical evidence |
  | content+resources | decoded content, operator state, resource scope | a resource dictionary alone cannot decide; needs use context |
  | colour/ICC | ICC bytes, default colour spaces, output intents, overprint, transparency | cross-object identity and inheritance |
  | image/JPX | image dictionaries and JPEG 2000 boxes | JPX container semantics differ from the PDF dictionary |
  | font program+glyph use | used glyphs, CMaps, embedded programs | presence of `/FontFile` is not embedding proof |
  | interactive/revisions | annotations, actions, signatures, revisions | traversal and ownership matter |
  | XMP/RDF | XMP packets, schemas, extension schemas | prefixes are not namespaces; several packets |
  | associated files | `/AF`, file specs, `/AFRelationship`, MIME | vocabulary and placement only settled by TN0010 A027 |

- **0.8 native**: `impl` = evaluator covered the profile predicate;
  `partial` = evaluator existed but only for a documented subset of
  documents (it never produced a pass outside that subset); `none` = no
  evaluator. Totals: 3 impl, 89 partial, 54 none.

  The rewrite evaluates all 146 rules since #42. Where a row has been
  reviewed for the rewrite, this column says `full` and the last column
  names the PR (31 rows so far). The other rows still show the 0.8 value and
  0.8's limits: they are not re-classified yet, so read them as history,
  not as the rewrite's coverage. The rewrite's measured correctness is the
  conformance run (`tools/conformance`: 962 of 998 veraPDF test files as
  expected, 36 explained deviations).
- **Known limits in 0.8**: first sentences of the 0.8 scope note. They tell
  the rewrite which sub-cases were *not* covered and so have no regression
  evidence yet.

## 2. veraPDF runtime behaviour to keep in mind

veraPDF (Greenfield parser, 1.30.3 inspected) is the reference
implementation people compare against, but it is not an oracle. Findings
from source reading and controlled fixtures:

1. **Zero-instance rules count as passed.** A rule with no target objects is
   not evaluated, but the report shows it as `PASSED`. StrictPDF must report
   "not applicable" or "not decided" instead.
2. **Traversal-wide deduplication by model id.** An object reached twice is
   checked once. With XMP this hides violations: a bad property in the
   Catalog packet is skipped when an equal property id was already seen in a
   Page packet (measured false negative for R-6.6.2.3.1-2), and with a shared
   stream R-6.6.4-1 "passes" with zero checks.
3. **Xref-enumerated objects are traversed even if unreachable** from the
   Catalog; physical bytes not in the xref are not.
4. **Synthetic document-wide booleans.** R-6.1.4-2 has one `CosXRef` per
   document, set false by the first bad separator and never reset; for a
   stream-only file it is a default `true` (a pass without a classic table).
   StrictPDF says not applicable for stream-only files.
5. **Post-EOF size is a signed byte.** The tail length is searched in the last
   1024 bytes and narrowed to a Java `byte`, so 256 junk bytes wrap to 0 and
   pass R-6.1.3-3.
6. **Header comment defaults.** If the second line is not `%` plus four bytes,
   all four values become 0 and R-6.1.2-2 fails, even for a truncated short
   comment that StrictPDF can't establish.
7. **Deferred rules.** R-6.2.2-2 and R-6.8-4 run after traversal; the
   `gOutputCS` profile variable is updated as output-intent objects are
   visited, *after* rules on the current object run (order dependence).
8. **No universal "unknown".** Missing data becomes a null COS object, an
   empty link, a false property or an exception, depending on the path.
   Parse exceptions produce *no* rule result, which is not a pass.

## 3. Technical Note 0010 interpretations that apply to PDF/A-3

TN0010 (PDF Association, reviewed by ISO TC 171 SC 2 WG 5) is the only
settled interpretation source. Items with Part 3 effect:

| Item | Interpretation | Rules affected |
|---|---|---|
| A002, A003 | Named resources must be defined in the *explicitly associated* Resources (Page, Form, Tiling Pattern, Type 3 font, annotation appearance); page-tree inheritance does not count | R-6.2.2-2 |
| A004 | Count q/Q nesting per content stream, not across Forms | R-6.1.13-8 |
| A005 | Name and string length use decoded bytes | R-6.1.13-3, -4 |
| A007 | CID limit applies to CMap syntax | R-6.1.13-10 (profile's `maximalCID` may differ) |
| A008 | Vertical metrics consistency is out of scope | R-6.2.11.5-1 |
| A010 | Unreferenced named resources only need low-level syntax (§6.1.2–6.1.13) | all resource rules |
| A011/A015 | Setting a resource in the graphics state is use; device colours must be device-independent even when unused | R-6.2.4.3-2…-4 |
| A016 | CharSet/CIDSet are optional | R-6.2.11.4.2-1, -2 |
| A018 | Non-zero reals between ± the minimum are prohibited | R-6.1.13-5 |
| A019 | Maximum real: "approximately" wording, practical limit unresolved | R-6.1.13-2 |
| A020 | Validate XMP values by type only | R-6.6.2.3.1-2 |
| A021 | `xmpMM:History` is only a "should" | none |
| A023 | Button widget normal appearance is a subdictionary; multiple widgets via parent field | R-6.3.3-3, -4 |
| A024 | OPM 1 prohibited with ICCBased CMYK when the matching overprint is on | R-6.2.4.2-2 (clause label differs) |
| A025 | Embedded CMap `usecmap` should only name predefined CMaps | R-6.2.11.3.3-3 |
| A026 | DeviceGray allowed for soft-mask images | R-6.2.4.3-4 |
| A027 | `/AFRelationship` required on the file spec; each embedded file spec in at least one `/AF` array; may be in several | R-6.8-3, R-6.8-4 |
| A028 | Default colour spaces must be in the explicitly associated Resources | R-6.2.2-2 |
| A029 | Missing `valueType`/`field` equals empty array | R-6.6.2.3.3-6, -15, -17 |

## 4. Per-rule table

### 6.1 File structure

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.1.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L10) | header starts at zero and matches the PDF 1.0–1.7 pattern | `CosDocument`; syntax/structure | impl | Evaluates the pinned header predicate; not a complete file-structure compliance proof. |
| [R-6.1.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L23) | the four inspected header bytes each exceed 127 | `CosDocument`; syntax/structure | partial | On a supported parsed header, reads original bytes after the complete LF, CR or CRLF EOL: `%` and then four unsigned bytes; it never scans ahead. The first observed wrong marker or low byte fails with its one-byte original-input span … |
| [R-6.1.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L38) | last file identifier is present and nonempty | `CosDocument`; syntax/structure | impl | Depends on verified selected trailer evidence; only the profile's ID predicate is covered. |
| [R-6.1.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L50) | trailer encryption flag is not true | `CosTrailer`; syntax/structure | impl | Detects encryption presence; does not decrypt or validate security handlers. |
| [R-6.1.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L60) | no bytes follow the final EOF marker | `CosDocument`; syntax/structure | partial | Uses the final owned EOF region in a verified physical inventory, independent of historical revision selection; supports verified classic and xref-stream histories. |
| [R-6.1.4-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L74) | xref line endings satisfy the model's PDF/A predicate | `CosXRef`; syntax/structure | partial | Checks original separator bytes for each physically established classic revision, independent of selected history; LF, CR and CRLF pass. Extra established whitespace fails at its first extra byte, even if a later revision is incomplete. |
| [R-6.1.6-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L84) | hexadecimal strings have an even digit count | `CosString`; syntax/structure | full | ISO 19005-3:2012 §6.1.6 requires even parity; ISO 32000-1:2008 §7.3.4.3 ignores whitespace and otherwise permits an odd final nibble to be padded. Rewrite (#16, #37): parity counts every character other than whitespace, skipped ones included (veraPDF hexCount). |
| [R-6.1.6-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L96) | hexadecimal strings contain only hex digits | `CosString`; syntax/structure | full | ISO 32000-1:2008 §7.3.4.3 defines the hexadecimal alphabet, applied through ISO 19005-3:2012 §5.1. Rewrite (#37): the lexer skips and counts characters other than digits and whitespace (veraPDF containsOnlyHex) instead of rejecting the file. |
| [R-6.1.7.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L106) | declared stream length equals actual length | `CosStream`; syntax/structure | none | – |
| [R-6.1.7.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L119) | stream and endstream delimiters meet the model's EOL predicates | `CosStream`; syntax/structure | partial | Reuses selected-effective indexed-stream enumeration and `BoundaryEvidence`, including graph-unreachable streams and supported xref/object-stream containers. |
| [R-6.1.7.1-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L129) | profile checks F, FFilter and FDecodeParms absent; ISO text prints FDecodeParams; owner policy covers both spellings | `CosStream`; syntax/structure | partial | Direct non-null `/F`, `/FFilter`, `/FDecodeParams`, and `/FDecodeParms` occurrences fail with key provenance. The owner-approved project policy covers both decode-parameter spellings … |
| [R-6.1.7.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L141) | stream filter is in the profile list, or Crypt uses Identity | `CosFilter`; syntax/structure | partial | Uses bounded selected-effective indexed-stream enumeration and resolved filter evidence, including ordered arrays and supported indirect values. |
| [R-6.1.8-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L153) | the model's Unicode name has valid UTF-8 | `CosUnicodeName`; syntax/structure | full | ISO 19005-3:2012 §6.1.8 makes these categories mandatory; ISO 32000-1:2008 §7.3.5 identifies their decoded name bytes as UTF-8. Rewrite (#36): font `/BaseFont`, Separation/DeviceN colorant names and structure types checked as written; see "UTF-8 names". |
| [R-6.1.9-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L167) | indirect object spacing satisfies the model's PDF/A predicate | `CosIndirect`; syntax/structure | partial | Checks every directly serialized indexed definition retained in a complete verified inventory, including supported classic and stream-only revision histories. |
| [R-6.1.10-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L177) | inline-image filter or abbreviation is in the profile list | `CosIIFilter`; syntax/structure | partial | Parses a validated inline-image header through `ID`, retaining the unique `/Filter` or `/F` key span and value spans. Failure-only evaluation supports direct filter names and flat arrays of names … |
| [R-6.1.12-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L189) | permissions dictionary has only UR3 and DocMDP entries | `PDPerms`; interactive/revisions | full | Catalog `/Perms` key names (direct or indirect) (#33) |
| [R-6.1.12-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L203) | if permissions contain DocMDP, digest-location, method and value keys are absent | `PDSigRef`; interactive/revisions | full | `/Reference` dictionaries of field signatures; DocMDP read as a `/Perms` key (#33) |
| [R-6.1.13-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L218) | integer is in the signed 32-bit range | `CosInteger`; syntax/structure | partial | Scans syntax in indexed direct and compressed object definitions across supported verified revisions, each revision's trailer, and supported page/Form/tiling-pattern/Type 3 content streams. |
| [R-6.1.13-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L230) | real is within plus or minus 3.403e38 | `CosReal`; syntax/structure | partial | Shares the indexed-object, trailer and supported-content coverage of `R-6.1.13-1`. Real magnitudes above 3.403e38 fail … |
| [R-6.1.13-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L242) | string length is less than 32768 | `CosString`; syntax/structure | partial | Scans decoded strings and dictionary-key names in indexed direct and compressed definitions across supported verified revisions, each revision's trailer, and supported page/Form/tiling-pattern/Type 3 content streams. |
| [R-6.1.13-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L254) | name representation length is at most 127 | `CosName`; syntax/structure | partial | Shares the indexed-object, trailer and supported-content coverage of `R-6.1.13-3`. Decoded name lengths include `#xx` escapes; over-limit findings retain source coordinates and survive incomplete later evidence. |
| [R-6.1.13-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L266) | real is zero or its absolute value is at least 1.175e-38 | `CosReal`; syntax/structure | partial | Shares the indexed-object, trailer and supported-content coverage of `R-6.1.13-1`. Nonzero real magnitudes below 1.175e-38 fail; zero passes. |
| [R-6.1.13-7](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L278) | indirect-object count is at most 8388607 | `CosDocument`; syntax/structure | partial | Counts in-use and compressed entries of the selected revision's effective xref (free entries excluded; trailer `/Size` and sparse high object numbers are not counted). |
| [R-6.1.13-8](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L290) | graphics save nesting is at most 28 | `Op_q_gsave`; syntax/structure | partial | Interpreted page streams and invoked Forms retain their existing per-context counting, including failures from incomplete or unbalanced page/Form content. |
| [R-6.1.13-9](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L302) | DeviceN component count is at most 32 | `PDDeviceN`; syntax/structure | full | size of the DeviceN names array, over the spot colour facts (#34) |
| [R-6.1.13-10](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L314) | maximum CID is at most 65535 | `CMapFile`; syntax/structure | full | largest CID of an embedded CMap's own `cidrange`/`cidchar` lists, as veraPDF's `getMaxCID` (#34) |
| [R-6.1.13-11](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L326) | each bounding-box dimension is between 3 and 14400 inclusive | `CosBBox`; syntax/structure | full | Media/CropBox inherited, Bleed/Trim/ArtBox own, as veraPDF's PDPage; an array that is not four numbers fails (#34) |

### 6.2 Graphics, fonts, colour

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.2.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L339) | an undefined operator instance always fails | `Op_Undefined`; content+resources | partial | A proven unknown operator in page content, reached Forms, selected effective indexed Form/tiling-pattern streams, or CharProc streams of a Type 3 font selected by `Tf` in interpreted page/reached-Form content fails with object identity, … |
| [R-6.2.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L351) | the content model reports no inherited resource names | `PDContentStream`; content+resources | full | `content::inherited`: names used by page content whose page takes `/Resources` from the page tree, and names other streams (Form, tiling pattern, Type 3 glyph, appearance, soft-mask group) find only in the page's resources (`InheritedResourceFact`, #40) |
| [R-6.2.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L365) | output ICC class is printer or monitor, space is RGB, CMYK or Gray, and version is below 5 | `ICCOutputProfile`; colour/ICC | partial | Checks header fields after bounded header/tag-table structure checks. ICC tag semantics and complete ICC profile validity are not established. |
| [R-6.2.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L381) | all output intents share the same indirect output profile according to the model | `OutputIntents`; colour/ICC | partial | Compares indirect object/generation identity, not bytes. Structural header/tag-table inspection is not complete ICC profile conformance. |
| [R-6.2.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L393) | GTS_PDFX output intents do not contain DestOutputProfileRef | `PDOutputIntent`; colour/ICC | partial | Evaluates each sufficiently interpreted output-intent dictionary; malformed or missing subtype evidence is indeterminate. |
| [R-6.2.4.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L405) | input ICC class, colour space and version match the profile's allowed sets | `ICCInputProfile`; colour/ICC | partial | Evaluated only for ICCBased spaces actually selected by supported Page/reached-Form content (`CS`/`cs`, device-default dispatch) and direct `/ColorSpace` on invoked images; unreferenced resources are exempt (§6.2.2). |
| [R-6.2.4.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L421) | ICCBased CMYK has overprint disabled or OPM zero | `PDICCBasedCMYK`; colour/ICC | full | Rewrite (#39): `CmykOverprintFact` per painted side, forms and Type 3 glyphs resolved with the inherited state; see "Overprinting ICCBased CMYK". |
| [R-6.2.4.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L435) | DeviceRGB resolves to an RGB output colour space | `PDDeviceRGB`; colour/ICC | none | – |
| [R-6.2.4.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L445) | DeviceCMYK resolves to a CMYK output colour space | `PDDeviceCMYK`; colour/ICC | none | – |
| [R-6.2.4.3-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L455) | DeviceGray has a non-null output colour space | `PDDeviceGray`; colour/ICC | none | – |
| [R-6.2.4.4-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L465) | the model reports DeviceN colorants present | `PDDeviceN`; colour/ICC | full | DeviceN spaces content uses, and those in `/Colorants`; process colorant names and `None` need no entry (#32) |
| [R-6.2.4.4-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L477) | same-name Separation tint and alternate definitions are consistent according to the model | `PDSeparation`; colour/ICC | full | Separation spaces compared as object shapes (references followed, streams by decoded data) (#32) |
| [R-6.2.5-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L487) | TR is absent | `PDExtGState`; content+resources | partial | Failure-only for supported Page, inherited-resource and reached-Form `gs` uses, and `gs` in a selected coloured Type 1 pattern with a direct Pattern colour-space selection and verified own resources … |
| [R-6.2.5-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L497) | TR2 is absent or Default | `PDExtGState`; content+resources | partial | Failure-only for unique direct `/TR2 /Identity` in a verified indirect or inline ExtGState referenced by Page `gs`. The Page prefix through that use is limited to valid `q`, `Q` and resolved `gs`, with no stack underflow or exhausted limits … |
| [R-6.2.5-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L507) | HTP is absent | `PDExtGState`; content+resources | partial | Failure-only for a unique direct non-null `/HTP` in a verified indirect or inline ExtGState referenced by Page `gs` within the `q`/`Q`/`gs`-only prefix; painting is not required. |
| [R-6.2.5-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L517) | halftone type is 1 or 5 | `PDHalftone`; content+resources | full | ExtGState `/HT` halftones and type 5 components (#31) |
| [R-6.2.5-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L529) | HalftoneName is absent | `PDHalftone`; content+resources | full | HalftoneName string or name, or an `/HT` name other than Default (#31) |
| [R-6.2.5-6](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L539) | profile checks component `/TransferFunction` using raw parent-key names; it skips the Table 134 `/Default` condition. StrictPDF adds a limited private failure-only Page `gs` slice using output-profile device-space context; no-finding cases remain indeterminate. | `PDHalftone`; content+resources | full | component key and TransferFunction presence, as the profile test reads (#31) |
| [R-6.2.6-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L551) | Rendering intent is one of the four standard names. Private failure-only coverage includes supported root-Page/invoked-Form `ri`, root-Page-selected coloured Type 1 Patterns, uncoloured Type 1 Patterns selected through direct named `[/Pattern /DeviceRGB]` resources with three numeric components or `[/Pattern /DeviceGray]` resources with one numeric component or `[/Pattern /DeviceCMYK]` resources with four numeric components or direct `[/Pattern [/CalGray dictionary]]` with one numeric component or direct `[/Pattern [/CalRGB dictionary]]` or `[/Pattern [/Lab dictionary]]` with three numeric components, supported Page/Form ExtGState `/RI`, and narrow Page/Form Image `/Intent`. DeviceGray and DeviceCMYK DefaultGray/DefaultCMYK/OutputIntent compliance, CalGray/CalRGB calibration validity, Lab parameter validity and other bases remain outside this slice; no-finding cases remain Indeterminate. A separate owner-approved failure-only base-PDF stream-definition slice covers selected direct device-backed and shape-only CalGray/CalRGB/Lab-backed `ri`-only patterns without claiming execution. | `CosRenderingIntent`; colour/ICC | partial | Failure-only for supported root-Page and invoked-Form direct `ri`, selected Type 1 coloured/uncoloured Pattern `ri`, selected ExtGState `/RI`, and narrow Page/Form image `/Intent` paths. |
| [R-6.2.8-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L563) | image Alternates is absent | `PDXImage`; image/JPX | partial | Failure-only evaluation scans verified selected-effective indexed streams, identifies image dictionaries from a unique direct `/Subtype /Image` and optional unique direct `/Type /XObject`, then reports any top-level decoded `/Alternates` key regardless of value. |
| [R-6.2.8-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L573) | image OPI is absent | `PDXImage`; image/JPX | partial | Uses the same verified selected-effective indexed-stream and direct image-identification evidence as `R-6.2.8-1`. |
| [R-6.2.8-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L583) | image Interpolate is false | `PDXImage`; image/JPX | partial | Failure-only evaluation reports a direct true or non-Boolean value, or a supported once-resolved indirect true, non-Boolean, or stream target. Findings point to the original direct value or declaring reference span … |
| [R-6.2.8.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L621) | JPEG 2000 has one, three or four colour channels | `JPEG2000`; image/JPX | full | JP2 header of images with `/JPXDecode` as veraPDF's `JPEG2000.fromStream` (#35) |
| [R-6.2.8.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L633) | JPEG 2000 has an overriding colour space or satisfies the profile's colour-specification count alternatives | `JPEG2000`; image/JPX | full | JP2 header of images with `/JPXDecode` as veraPDF's `JPEG2000.fromStream` (#35) |
| [R-6.2.8.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L645) | JPEG 2000 has an overriding colour space or method 1, 2 or 3 | `JPEG2000`; image/JPX | full | JP2 header of images with `/JPXDecode` as veraPDF's `JPEG2000.fromStream` (#35) |
| [R-6.2.8.3-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L657) | JPEG 2000 has an overriding colour space, no enum colour space, or enum value other than 19 | `JPEG2000`; image/JPX | full | JP2 header of images with `/JPXDecode` as veraPDF's `JPEG2000.fromStream` (#35) |
| [R-6.2.8.3-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L667) | JPEG 2000 has no bpcc box and bit depth is 1 through 38 | `JPEG2000`; image/JPX | full | JP2 header of images with `/JPXDecode` as veraPDF's `JPEG2000.fromStream` (#35) |
| [R-6.2.8-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L593) | image is a mask, has no bit depth, or has depth 1, 2, 4, 8 or 16 | `PDXImage`; image/JPX | partial | Applies ISO 32000-1:2008 §8.9.5.1 Table 89 through ISO 19005-3:2012 §5.1. |
| [R-6.2.8-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L607) | mask bit depth is absent or 1 | `PDMaskImage`; image/JPX | partial | Applies ISO 32000-1:2008 §8.9.5.1 Table 89 through ISO 19005-3:2012 §5.1. |
| [R-6.2.9-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L680) | Form excludes PS Subtype2, PS entry and OPI | `PDXForm`; content+resources | none | – |
| [R-6.2.9-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L690) | Form Ref entry is absent | `PDXForm`; content+resources | none | – |
| [R-6.2.9-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L700) | XObject subtype is not PS | `PDXObject`; content+resources | none | – |
| [R-6.2.10-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L710) | blend mode is in the profile's standard-mode list | `CosBM`; colour/ICC | none | – |
| [R-6.2.10-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L724) | page has an output colour space, a group colour space, or no transparency | `PDPage`; colour/ICC | full | Rewrite (#38): `PageTransparencyFact` per page (content and annotation appearances) with the `/Group` `/CS`; see "Page transparency". |
| [R-6.2.11.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L736) | font Type is Font | `PDFont`; font program+glyph use | partial | Evaluates discovered page Font resources, not all PDF model objects or actual text use. |
| [R-6.2.11.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L753) | font subtype is in the profile's seven-subtype list | `PDFont`; font program+glyph use | partial | Supported declarations include Type1/MMType1, TrueType, Type3, Type0, CIDFontType0/2; this evaluator checks the dictionary subtype only. Separate SFNT directory evidence is not a PDF/A rule result. |
| [R-6.2.11.2-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L772) | font is Type3 or the model has a font name | `PDFont`; font program+glyph use | none | – |
| [R-6.2.11.2-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L786) | simple font is standard or FirstChar is present | `PDSimpleFont`; font program+glyph use | none | – |
| [R-6.2.11.2-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L799) | simple font is standard or LastChar is present | `PDSimpleFont`; font program+glyph use | none | – |
| [R-6.2.11.2-6](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L812) | simple font is standard or Widths count equals LastChar minus FirstChar plus one | `PDSimpleFont`; font program+glyph use | none | – |
| [R-6.2.11.2-7](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L828) | font-file subtype is absent or Type1C, CIDFontType0C or OpenType | `PDFont`; font program+glyph use | partial | Checks accessible FontFile3 dictionary/stream evidence; directory-level SFNT inspection is limited to the supported TrueType-outline subset and does not prove full font-program validity. |
| [R-6.2.11.3.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L844) | Type0 CMap is Identity-H/V or its registry, ordering and supplement agree as specified | `PDType0Font`; font program+glyph use | none | – |
| [R-6.2.11.3.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L861) | CIDFontType2 has CIDToGIDMap unless no font file is present | `PDCIDFont`; font program+glyph use | full | CIDToGIDMap fact and TrueType program parse (#28) |
| [R-6.2.11.3.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L873) | CMap name is on the predefined list or the model finds an embedded file | `PDCMap`; font program+glyph use | none | – |
| [R-6.2.11.3.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L887) | CMap WMode matches its dictionary WMode | `CMapFile`; font program+glyph use | none | – |
| [R-6.2.11.3.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L900) | referenced CMap name is on the predefined list | `PDReferencedCMap`; font program+glyph use | none | – |
| [R-6.2.11.4.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L914) | font is Type3 or Type0, uses rendering mode 3, or has a font file | `PDFont`; font program+glyph use | full | text shows (Tf/Tr/gs, per content stream) and program parse (#30) |
| [R-6.2.11.4.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L926) | glyph uses rendering mode 3, or presence is unknown or true | `Glyph`; font program+glyph use | partial | `content::glyphs` GlyphFact.present outside rendering mode 3 (#42); Type 1/CFF programs (#43); Type 0 fonts (#44); predefined CMaps other than Identity still Indeterminate |
| [R-6.2.11.4.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L938) | unembedded or non-subset Type1 font, missing CharSet, or listed glyphs satisfy the CharSet predicate | `PDType1Font`; font program+glyph use | full | Type 1 and CFF program charsets (#29) |
| [R-6.2.11.4.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L948) | unembedded or non-subset CID font, missing CIDSet, or listed glyphs satisfy the CIDSet predicate | `PDCIDFont`; font program+glyph use | full | CFF and TrueType program CIDs, CIDSet bits (#29) |
| [R-6.2.11.5-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L958) | glyph is invisible, either width is unknown, or widths differ by at most 1 | `Glyph`; font program+glyph use | partial | `content::glyphs` dictionary vs program width, tolerance 1 (#42); Type 1/CFF programs (#43); Type 0 fonts (#44); predefined CMaps other than Identity still Indeterminate |
| [R-6.2.11.6-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L971) | symbolic font or nonsymbolic cmap count satisfies the model's cmap30-dependent test | `TrueTypeFontProgram`; font program+glyph use | full | sfnt cmap records (#28) |
| [R-6.2.11.6-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L981) | symbolic font or allowed encoding and Unicode-compliant Differences | `PDTrueTypeFont`; font program+glyph use | full | non-symbolic simple TrueType fonts: Encoding name or BaseEncoding MacRoman/WinAnsi; with `/Differences`, an embedded program must parse, have a (3,1) cmap and every name must be in the Adobe Glyph List (`content::glyph_list`, #41) |
| [R-6.2.11.6-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L995) | nonsymbolic font or no Encoding entry | `PDTrueTypeFont`; font program+glyph use | none | – |
| [R-6.2.11.6-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1005) | nonsymbolic font, one cmap, or cmap30 present | `TrueTypeFontProgram`; font program+glyph use | full | sfnt cmap records (#28) |
| [R-6.2.11.8-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1017) | glyph name is not .notdef | `Glyph`; font program+glyph use | partial | `content::glyphs` GlyphFact.name in every rendering mode (#42); Type 1/CFF programs (#43); Type 0 fonts (#44); predefined CMaps other than Identity still Indeterminate |

### 6.3 Annotations

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.3.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1027) | annotation subtype belongs to the profile's allowed list | `PDAnnot`; interactive/revisions | partial | Only annotations reached through verified page trees and supported arrays are evaluated; missing or malformed names are indeterminate. |
| [R-6.3.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1041) | Popup annotation or F flag entry present | `PDAnnot`; interactive/revisions | partial | Malformed or unavailable flags remain indeterminate; incomplete discovery never proves absence. |
| [R-6.3.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1053) | when F exists, required print bit is set and four excluded bits are clear | `PDAnnot`; interactive/revisions | partial | Nonnegative integer tokens are reduced modulo 512 to evaluate the mapped profile bits through bit position 9, with shared work charged per token byte; this remains exact above `u64::MAX`. |
| [R-6.3.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1070) | zero-size, Popup or Link annotation, or AP exists | `PDAnnot`; interactive/revisions | partial | Supported page-array occurrences only; exact decimal comparisons resolve direct or bounded indirect numeric coordinates through the selected-revision resolver, including its supported first-revision compressed members. |
| [R-6.3.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1080) | AP is absent or contains only N according to the model | `PDAnnot`; interactive/revisions | partial | Direct and indirect appearance dictionaries are supported; empty or extra-key dictionaries fail. Complete applicability is not established. |
| [R-6.3.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1092) | button widget with normal appearance has a dictionary containing appearances | `PDAnnot`; interactive/revisions | partial | Uses supported direct or verified inherited field type and the inspected veraPDF runtime's nonempty stream-valued state interpretation; it does not validate stream contents. |
| [R-6.3.3-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1104) | non-button normal appearance is a stream | `PDAnnot`; interactive/revisions | partial | Distinguishes indirect stream objects from direct or indirect dictionaries; unsupported, unresolved and limited evidence remains conservative. |

### 6.4 Interactive forms

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.4.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1117) | widget has neither A nor AA | `PDWidgetAnnot`; interactive/revisions | partial | Reconciles supported page Widgets and field-tree membership; null keys and incomplete discovery remain conservative. |
| [R-6.4.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1129) | form field has no AA | `PDFormField`; interactive/revisions | partial | The profile predicate does not check field `/A`; ISO/profile discrepancy U4 remains unresolved. |
| [R-6.4.1-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1139) | NeedAppearances is absent or false | `PDAcroForm`; interactive/revisions | partial | Direct/indirect AcroForm and Boolean values are supported; malformed and unresolved evidence is indeterminate. |
| [R-6.4.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1149) | AcroForm XFA is absent | `PDAcroForm`; interactive/revisions | partial | Key presence does not require resolving the payload; explicit null is indeterminate. |
| [R-6.4.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1159) | document NeedsRendering is false | `CosDocument`; interactive/revisions | partial | Present false and null are indeterminate because the profile and ISO key-presence restriction differ; true fails. |
| [R-6.4.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1169) | signature ByteRange covers the entire document according to the model | `PDSignature`; interactive/revisions | full | ByteRange against the `/Contents` string position and the signed revision's `%%EOF`, as veraPDF's SignatureParser (#33) |
| [R-6.4.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1182) | signing certificate is present in PKCS data | `PKCSDataObject`; interactive/revisions | full | at least one well-formed X.509 certificate in the SignedData, as veraPDF (#33) |
| [R-6.4.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1195) | PKCS data contains exactly one SignerInfo | `PKCSDataObject`; interactive/revisions | full | exactly one SignerInfo; unreadable data counts 0 (#33) |

### 6.5 Actions

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.5.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1210) | action subtype is in the profile's allowed list | `PDAction`; interactive/revisions | partial | Graph and applicability are bounded; incomplete discovery remains conservative. |
| [R-6.5.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1224) | named action is NextPage, PrevPage, FirstPage or LastPage | `PDNamedAction`; interactive/revisions | partial | Only established Named actions are evaluated; unresolved names and subtype are conservative. |
| [R-6.5.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1238) | document has no additional actions | `PDDocument`; interactive/revisions | partial | Raw key presence fails even for null; runtime behavior differs for null. |
| [R-6.5.2-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1248) | page has no additional actions | `PDPage`; interactive/revisions | partial | One result per verified page; failed page-tree discovery remains indeterminate. |

### 6.6 Metadata

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.6.2.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1258) | document metadata is present | `PDDocument`; XMP/RDF | partial | Checks supported Catalog metadata resolution and stream dictionary evidence. An absent or wrong direct `/Type` remains Failed when `/Subtype` resolution errors … |
| [R-6.6.2.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1270) | XMP packet bytes attribute is absent | `XMPPackage`; XMP/RDF | partial | Inspects top-level `xpacket` processing instructions before the XML root in the selected Catalog packet and uniquely established `/Type /Metadata`, `/Subtype /XML` streams indexed in any verified revision, including graph-disconnected streams. |
| [R-6.6.2.1-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1280) | XMP packet encoding attribute is absent | `XMPPackage`; XMP/RDF | partial | Same current and historical indexed `/Type /Metadata`, `/Subtype /XML` stream scope as `R-6.6.2.1-2`; an exact `encoding` pseudo-attribute in a top-level pre-root `xpacket` processing instruction fails. |
| [R-6.6.2.1-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1290) | XMP serialization is valid according to the model | `XMPPackage`; XMP/RDF | partial | Malformed XML fails in the selected Catalog packet and uniquely typed current or historically indexed Metadata XML streams. |
| [R-6.6.2.1-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1304) | XMP actual encoding is UTF-8 | `XMPPackage`; XMP/RDF | partial | Invalid UTF-8 bytes and a uniquely parsed XML declaration naming another encoding fail for uniquely established current or historically indexed Metadata XML streams. |
| [R-6.6.2.3.1-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1318) | property is predefined or defined in the main or current package | `XMPProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.1-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1328) | property value type is correct according to the model | `XMPProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.2-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1340) | extension schema object contains no undefined fields | `ExtensionSchemaObject`; XMP/RDF | none | – |
| [R-6.6.2.3.3-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1352) | extension schema container is a valid bag and has the model's expected prefix | `ExtensionSchemasContainer`; XMP/RDF | none | – |
| [R-6.6.2.3.3-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1365) | schema name is valid text and has the expected prefix | `ExtensionSchemaDefinition`; XMP/RDF | none | – |
| [R-6.6.2.3.3-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1378) | schema namespace URI is valid and has the expected prefix | `ExtensionSchemaDefinition`; XMP/RDF | none | – |
| [R-6.6.2.3.3-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1391) | schema prefix is valid text and has the expected prefix | `ExtensionSchemaDefinition`; XMP/RDF | none | – |
| [R-6.6.2.3.3-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1404) | schema property sequence is valid and its prefix is absent or expected | `ExtensionSchemaDefinition`; XMP/RDF | none | – |
| [R-6.6.2.3.3-6](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1417) | schema value-type sequence is valid and its prefix is absent or expected | `ExtensionSchemaDefinition`; XMP/RDF | none | – |
| [R-6.6.2.3.3-7](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1430) | property name is valid text and has the expected prefix | `ExtensionSchemaProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.3-8](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1443) | property value type is valid text, defined, and has the expected prefix | `ExtensionSchemaProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.3-9](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1457) | property category is external or internal, valid text and has the expected prefix | `ExtensionSchemaProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.3-10](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1471) | property description is valid text and has the expected prefix | `ExtensionSchemaProperty`; XMP/RDF | none | – |
| [R-6.6.2.3.3-11](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1484) | value-type name is valid text and has the expected prefix | `ExtensionSchemaValueType`; XMP/RDF | none | – |
| [R-6.6.2.3.3-12](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1497) | value-type namespace URI is valid and has the expected prefix | `ExtensionSchemaValueType`; XMP/RDF | none | – |
| [R-6.6.2.3.3-13](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1510) | value-type prefix is valid text and has the expected prefix | `ExtensionSchemaValueType`; XMP/RDF | none | – |
| [R-6.6.2.3.3-14](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1523) | value-type description is valid text and has the expected prefix | `ExtensionSchemaValueType`; XMP/RDF | none | – |
| [R-6.6.2.3.3-15](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1536) | value-type field sequence is valid and its prefix is absent or expected | `ExtensionSchemaValueType`; XMP/RDF | none | – |
| [R-6.6.2.3.3-16](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1549) | field name is valid text and has the expected prefix | `ExtensionSchemaField`; XMP/RDF | none | – |
| [R-6.6.2.3.3-17](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1562) | field value type is valid text, defined, and has the expected prefix | `ExtensionSchemaField`; XMP/RDF | none | – |
| [R-6.6.2.3.3-18](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1576) | field description is valid text and has the expected prefix | `ExtensionSchemaField`; XMP/RDF | none | – |
| [R-6.6.4-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1589) | main XMP package contains PDF/A identification | `MainXMPPackage`; XMP/RDF | partial | Checks supported `part`, `conformance`, `amd`, or `corr` property occurrences in selected Catalog XMP, including `amd`-only and `corr`-only identification; duplicate or incomplete evidence is indeterminate. |
| [R-6.6.4-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1599) | PDF/A identification part equals 3 | `PDFAIdentification`; XMP/RDF | partial | Same supported XMP parsing scope as above; an identified `amd`-only or `corr`-only packet no longer bypasses this required property predicate. |
| [R-6.6.4-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1611) | identification conformance is A, B or U | `PDFAIdentification`; XMP/RDF | partial | Evaluates the pinned predicate; an identified `amd`-only or `corr`-only packet no longer bypasses this required property predicate. A passing value does not establish that the document satisfies that conformance level. |
| [R-6.6.4-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1623) | part-property prefix is absent or pdfaid | `PDFAIdentification`; XMP/RDF | partial | ISO 19005-3:2012 §6.6.4 Table 8 prescribes the prefix; the pinned profile predicate is `partPrefix == null // partPrefix == "pdfaid"`. |
| [R-6.6.4-5](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1635) | conformance-property prefix is absent or pdfaid | `PDFAIdentification`; XMP/RDF | partial | ISO 19005-3:2012 §6.6.4 Table 8 prescribes the prefix; the pinned profile predicate is `conformancePrefix == null // conformancePrefix == "pdfaid"`. |
| [R-6.6.4-6](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1647) | amendment-property prefix is absent or pdfaid | `PDFAIdentification`; XMP/RDF | partial | ISO 19005-3:2012 §6.6.4 Table 8 prescribes the prefix; the pinned profile predicate is `amdPrefix == null // amdPrefix == "pdfaid"`. |
| [R-6.6.4-7](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1659) | corrigendum-property prefix is absent or pdfaid | `PDFAIdentification`; XMP/RDF | partial | ISO 19005-3:2012 §6.6.4 Table 8 prescribes the prefix; the pinned profile predicate is `corrPrefix == null // corrPrefix == "pdfaid"`. |

### 6.8 Embedded / associated files

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.8-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1671) | embedded file Subtype matches the profile's MIME-like regular expression | `EmbeddedFile`; associated files | partial | Only discovered supported file specifications and stream dictionaries are inspected. |
| [R-6.8-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1683) | file specification without EF or with both F and UF | `CosFileSpecification`; associated files | partial | Traversal limited to supported name trees and Catalog `/AF` references. |
| [R-6.8-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1696) | file specification has AFRelationship | `CosFileSpecification`; associated files | partial | Checks presence in discovered specifications; full normative relationship ownership is not established. |
| [R-6.8-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1706) | file specification is associated according to the model | `CosFileSpecification`; associated files | partial | Supported graph traversal is incomplete; do not treat as complete Associated Files conformance. |

### 6.9

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.9-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1716) | optional-content configuration Name is nonempty | `PDOCConfig`; interactive/revisions | partial | Fails a verified selected-revision `/D` or `/Configs` configuration with a missing, directly or once-resolved null, or direct non-string `/Name`; also fails a once-resolved indirect non-stream, non-null, non-string target. |
| [R-6.9-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1726) | optional-content configuration Name is not duplicated | `PDOCConfig`; interactive/revisions | partial | Failure-only exact comparison of nonempty decoded Unicode scalar sequences, using strict Table D.2 PDFDocEncoding and BOM-prefixed UTF-16BE (including valid surrogate pairs). |
| [R-6.9-3](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1738) | model reports no OCG missing from Order | `PDOCConfig`; interactive/revisions | partial | Fails when a verified selected-revision OCG from a fully checked direct or once-resolved `/OCGs` array is omitted from a fully checked direct or once-resolved `/Order`. |
| [R-6.9-4](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1750) | optional-content configuration AS is absent | `PDOCConfig`; interactive/revisions | partial | Fails any direct non-null `/AS` value, irrespective of type, and a once-resolved indirect non-null, non-stream, non-reference target. |

### 6.10

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.10-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1760) | document has no alternate presentations | `PDDocument`; interactive/revisions | partial | ISO 19005-3:2012 §6.10 prohibits the local name-dictionary key; ISO 32000-1:2008 §7.3.10 supports equivalent direct/indirect values. Checks the verified selected Catalog and its inline or once-resolved non-stream `/Names` dictionary with unique local keys. |
| [R-6.10-2](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1770) | page PresSteps is absent | `PDPage`; interactive/revisions | partial | Evaluates verified Page leaves of the selected tree. Absence, direct or once-resolved indirect null, an absent selected-effective-xref entry, and an exact-generation free entry are treated as omitted under ISO 32000-1:2008 §§7.3.7 and 7.3.9. |

### 6.11

| Rule | Profile condition | Evidence the check needs | 0.8 native | Known limits in 0.8 |
|---|---|---|---|---|
| [R-6.11-1](https://github.com/veraPDF/veraPDF-validation-profiles/blob/fc5a92f2f8019232cc8890598a0f3a635588283f/PDF_A/PDFA-3B.xml#L1780) | catalog Requirements is absent | `CosDocument`; interactive/revisions | partial | Checks the verified selected-revision Catalog, including direct dictionaries and generation-zero compressed Catalog members resolved by the existing first-revision object-stream path when linearization is not declared. |

### Parse stops as facts (#48)

Jonny decided (2026-12-14) that a structural defect which stops the parse
counts as the §6.1 violation it is. The parser still returns exactly one
problem and no inventory; when its kind is one ISO 19005 names, the
verifier records it as a `ParseStopFact` (`FactKind::ParseStop`):

| Parser problem | Defect | Rule that fails |
|---|---|---|
| `XrefKeywordEol`: `xref` followed by white space on its own line, or the subsection header on the keyword's line | `XrefKeywordEol` | R-6.1.4-2 |
| `InvalidStreamEol`: `stream` followed by neither CR LF nor LF | `StreamKeywordEol` | R-6.1.7.1-2 |
| `EndstreamEol`: white space after the declared data that does not end with an EOL before `endstream` | `EndstreamEol` | R-6.1.7.1-2 |
| `StreamLength`: `endstream` in the object, but not where `/Length` ends the data | `StreamLength` | R-6.1.7.1-1 |

The file is then NonCompliant; every other rule stays Indeterminate, since
nothing past the defect was read. A stop at any other problem (an offset
that misses its object, object 0 without generation 65535, unindexed
bytes) is no rule's violation and leaves the file Indeterminate, as before.
Five veraPDF PDF_A-2b fail files are decided this way (6-1-4-t01-fail-a,
6-1-7-1-t01-fail-a/b, t02-fail-a, t03-fail-a).

### Graphics facts in the rewrite (#21)

- R-6.2.5-1..3, R-6.2.6-1, R-6.2.8-1..5, R-6.2.9-1..3 and R-6.2.10-1 are
  implemented over resource-based facts: every XObject and ExtGState in any
  resource dictionary that content discovery reaches, not only those a `Do` or
  `gs` invokes. That is a superset of veraPDF's objects; an unused resource can
  therefore fail a rule. No corpus file changed outcome because of it.
- A page without `/Contents` (#48) is scanned as empty content: its
  transparency, overprint and inherited-resource facts are complete and
  empty. Before, R-6.2.2-2 and R-6.2.10-2 stayed undecided on such pages
  (veraPDF 6-1-13-t09-pass-a/b).
- Content that nothing runs (#46): discovery still scans every Form, pattern
  and glyph stream a resource dictionary names, but undefined operators
  (R-6.2.2-1) and colour use (R-6.2.4.2-1, R-6.2.4.3-2..4, R-6.2.4.4-1/2)
  count only in streams reached from page content and annotation
  appearances through `Do`, pattern colour, Type 3 text and soft masks
  (`content::reached`; TN0010 A010, as veraPDF). Without it the veraPDF
  pass files 6-2-2-t01-pass-a and 6-2-4-3-t02-pass-b failed.
- Transparency group colour spaces (#46): the `/CS` of a page's `/Group`
  and of every run Form XObject's `/Group` (any `/S`, as veraPDF's
  `PDGroup`) is a `ColourUseFact` with source `Group`, taken as written
  (no DefaultRGB/DefaultCMYK substitution). R-6.2.4.3-2..4 judge it like
  any device use. The veraPDF PDF_A-2b 6.2.10 blending-space tests (12
  files) are caught by these rules.
- Initial colour (#47): in page content and annotation appearances, a path
  painting operator or text showing operator that paints with a fill or
  stroke colour nothing has set (`g`/`rg`/`k`/`cs` and their stroke forms,
  undone by `Q`) uses DeviceGray, after DefaultGray (`ColourSource::
  InitialColour`), as veraPDF's path and text operators do. Forms, patterns
  and glyphs inherit their colour and are not judged here.
- Inline images and R-6.2.8-3 (#47): veraPDF's `PDInlineImage` is a
  `PDXImage`, so `/I true` fails R-6.2.8-3 (a non-boolean reads as false).
  This replaces the supplementary `ISO-19005-3:2012/6.2.8.1/inline-image-interpolate`.
- Image `/Mask` and `/SMask` streams are facts with a role. R-6.2.8-4 checks
  only the XObject role (veraPDF exempts masks); R-6.2.8-5 checks only the
  Mask role (`PDMaskImage`).
- BM: a name, or the first name of an array, as veraPDF's `CosBM`.
- A content stream that fails to scan is still expanded, so its resources
  still give graphics facts; only an exhausted budget makes them incomplete.
- Halftones (#31): an ExtGState's `/HT` (a name, dictionary or stream)
  and, for HalftoneType 5, every dictionary-valued entry as a component
  keyed by its colorant, recursively, as veraPDF's PDHalftone. The name
  `/Default` reads as type 1 without a name; another name has no type and
  is its own HalftoneName. R-6.2.5-4..6 follow the profile tests: type 1
  or 5; no HalftoneName (a string or name); a TransferFunction exactly on
  components keyed other than Default and the four process colorants.
  0.8's output-profile context for -6 is not used. Corpus: Isartor
  6-5-3-t04-fail-b has `/HalftoneName (Default)` and fails -5.

### Inherited resources in the rewrite (#40)

- veraPDF's `PDResourcesHandler` holds the page resources, a flag for
  page-tree inheritance and, for any other stream, the stream's own
  resources. A lookup records the name in `inheritedResourceNames` when
  page content finds it in inherited page resources, or when another
  stream misses it in its own resources and finds it in the page's.
  A stream without `/Resources` (a Type 3 glyph falls back to the font's)
  looks only in the page's, so every name it finds there counts.
- Recorded uses: `gs`, `sh`, `BDC`/`DP` property names, `cs`/`CS`
  other than the device and Pattern families, Pattern `scn`/`SCN`,
  `Tf`, `Do` and inline-image `/ColorSpace` names (not the abbreviations).
  Device names go through the `/DefaultXXX` lookup, which veraPDF never
  marks inherited; undefined names are R-6.2.2-1's business, not this one.
- The scan records names per stream; `content::inherited` walks each page
  through forms, patterns, Type 3 glyphs and soft masks with that page's
  resources, plus annotation appearances, and checks definitions then.
- NotApplicable is reported as Passed, as for R-6.2.2-1.
- Corpus: TWG A002-pdfa2-fail-a/b/c and A003-pdfa2-fail-a fail; A003-pdfa1-pass-a
  fails as in 0.8 (its page content takes resources from the Pages node,
  allowed by PDF/A-1 but not PDF/A-3). 0.8 did not fail A002-fail-b.

### Overprinting ICCBased CMYK in the rewrite (#39)

- veraPDF builds `PDICCBasedCMYK` with the graphics state's `OPM` and the
  side's overprint flag only at path painting (`f`, `F`, `f*`, `S`, `s`,
  `B`, `B*`, `b`, `b*`) and text showing (sides by rendering mode). At
  colour selection (`cs`, `scn`, `k` …) it uses OPM 0 and no overprint,
  so selection alone never fails; `sh`, `Do` and images are not checked.
- Only a current space that is itself ICCBased with `/N 4` counts, also
  through `/DefaultCMYK` for `k`/`K` and `/DeviceCMYK`; Indexed bases,
  Separation/DeviceN alternates and Pattern spaces do not.
- `/OP` sets the stroking flag and, without `/op`, the non-stroking one
  (`PDExtGState.getNonStrokingOverprintControl`); non-boolean values
  and a non-integer `/OPM` leave the state unchanged.
- Form XObjects and Type 3 glyphs inherit the graphics state (veraPDF
  clones it); the scan keeps unset values symbolic and the resolver
  substitutes the painting state for each `Do`/text chain. Pages,
  annotation appearances, tiling patterns and soft-mask groups start from
  the initial state.
- The painting-state tracker (`content::paint`) is shared with page
  transparency (#38).
- Corpus: TWG A024-pdfa2-fail-a/b/c fail (as 0.8 did); A024 pass-b/c and
  A028 pass-a pass.

### Page transparency in the rewrite (#38)

- `gOutputCS` is the profile variable set from the first `GTS_PDFA1`
  output intent's `DestOutputProfile` colour space; any such intent
  passes every page.
- Transparency follows veraPDF's `OperatorFactory` and
  `TransparencyBehaviour`: each content stream starts from a fresh
  transparency state (not inherited into forms, glyphs or patterns);
  `gs` sets `/SMask` (counts when a dictionary; `/None` clears it),
  `/BM` (counts unless `/Normal` or `[/Normal]`; `/Compatible` counts),
  `/CA` (stroking) and `/ca` (non-stroking). Stroke operators check
  `/CA`, fills, `sh`, `Do` and inline images check `/ca`, text checks by
  rendering mode (3 and 7 paint nothing).
- Painted objects count too: a Form XObject with `/Group /S
  /Transparency` or transparent content; an image with an `/SMask`
  stream or `/SMaskInData` above 0; the tiling pattern selected with
  `scn`/`SCN` for the painted side; the glyph procedures of a Type 3
  font. A loop back to an object being judged counts as opaque.
- Annotation appearances (`/N`, `/R`, `/D` and their states) count as
  forms whatever their `/Subtype`. Annotation `/BM` is PDF 2.0 only.
- Simplification: a Type 3 font counts when any of its glyph procedures
  is transparent; veraPDF only looks at the glyphs of the shown codes.
- `containsGroupCS`: the page's `/Group` has a non-null `/CS`.
- Corpus: 17 files have transparent pages; all have a PDF/A output
  intent, so none fails.

### UTF-8 names in the rewrite (#36)

- `CosUnicodeName` objects in veraPDF are: font `/BaseFont`
  (`GFPDFont.getBaseFont`), the Separation colorant name and the DeviceN
  colorant names (`GFPDSeparation`, `GFPDDeviceN`), structure element
  `/S` (`GFPDStructElem`) and every `/RoleMap` key with its name value
  (`GFPDStructTreeRoot.getRoleMapNames`). Other names stay plain
  `CosName` and are not checked, though the syntax census notes them.
- veraPDF reads `/BaseFont` through `getNameKeyUnicodeValue` (UTF-8
  decode, broken bytes become U+FFFD) and re-encodes it as Latin-1
  before the check, so broken bytes pass as `?` and an accented letter
  written correctly in UTF-8 fails. The rewrite checks the decoded name
  bytes as written, as ISO 32000-1 §7.3.5 asks.
- The structure walk follows `/K` from `/StructTreeRoot`: a dictionary
  child is an element when its `/Type` is absent, not a name, or
  `/StructElem` (`TaggedPDFHelper.isStructElem`); marked-content and
  object references are not followed. Each element is visited once.
- Fonts and colorants come from the resource-based font and spot colour
  facts, a superset of what veraPDF reaches.
- Corpus: no file fails; 23 files stay Indeterminate where font or
  content facts are incomplete.

### JPEG 2000 in the rewrite (#35)

- Every image (XObject, Mask, SMask) whose filters include `/JPXDecode`
  carries a `JpxHeader`, read as veraPDF's `JPEG2000.fromStream`: the JP2
  signature box, then `ihdr` (NC; BPC read as a signed byte plus one, so
  255 "varying" gives 0), `bpcc` presence and every `colr` box (METH,
  APPROX, EnumCS) of the `jp2h` super box. The chosen colour
  specification is the first with APPROX 1, or the only one; without a
  signature every value keeps veraPDF's default (0 channels, depth 0).
- Only data whose single filter is `/JPXDecode` is read. Other filters
  before it, an encrypted document or external data leave the rules
  Indeterminate.
- R-6.2.8.3-2..4 pass when the image has a non-null `/ColorSpace`
  (`hasColorSpace`); -1 and -5 always apply.
- Corpus: no file in the 312-file set has JPEG 2000 images.

### Limits in the rewrite (#34)

- R-6.1.13-9 counts the entries of a DeviceN names array (names or not),
  over the same DeviceN spaces as R-6.2.4.4-1.
- R-6.1.13-10: the CMap program reader records the largest CID of the
  program's own `cidrange` (start CID plus range length) and `cidchar`
  entries; a `usecmap` CMap is not merged in (veraPDF merges it; a
  predefined CMap never exceeds 65535, an embedded one is its own
  subject). Corpus: TWG A007-pdfa2-fail-a/b map to CID 65791 and fail.
- R-6.1.13-11 reads page boxes as veraPDF's PDPage: MediaBox and
  CropBox from the nearest node that has the key (a non-array value
  gives no box), BleedBox, TrimBox and ArtBox from the page itself.
  Width and height are the absolute differences of the corners, each
  3 to 14 400 inclusive; an array with fewer than four numbers fails.

### Signatures in the rewrite (#33)

- Signatures are the `/V` dictionaries of fields (from `/AcroForm`
  `/Fields`, kids with `/T`) whose own or inherited `/FT` is `/Sig`, as
  veraPDF's PDSignatureField. Shared signature dictionaries count once.
- R-6.4.3-1 follows veraPDF's SignatureParser: the expected range is
  `[0, start of the /Contents string, its end, length to the %%EOF of the
  first revision whose startxref offset lies after the string, plus one
  CR, LF or CRLF]`. Where veraPDF takes the first startxref in its own list
  order, we take the nearest. At the end of the file the last length must
  match exactly; before more bytes it may leave out the end-of-line
  marker. No `/Contents` string fails; a signature in an object stream is
  Indeterminate (veraPDF has no file offset for it either).
- R-6.4.3-2/3 read `/Contents` with a minimal DER reader (BER indefinite
  lengths allowed): ContentInfo, SignedData, certificate count (each a
  `Certificate` sequence of tbs, algorithm and BIT STRING) and SignerInfo
  count. Data that does not parse counts as no certificates and no
  signers, as veraPDF's empty PKCS7 fallback; content types other than
  SignedData have none. Nothing is verified cryptographically, and 0.8's
  issuer/serial matching of the signing certificate is not kept.
- Corpus: no file in the 312-file set is signed or has `/Perms`.

### Spot colour spaces in the rewrite (#32)

- `SpotColourFact` reports every Separation and DeviceN (NChannel included)
  space where colour use facts follow spaces (`cs`/`CS`, painted images,
  inline images, shadings; Indexed bases, alternates, Pattern underlying
  spaces), plus the spaces of DeviceN `/Colorants`, once per stream.
  Spaces inside `/Colorants` are not colour uses (the device rules do not
  see their alternates); veraPDF links them, which can differ for a
  device alternate there.
- R-6.2.4.4-1 follows veraPDF's `areColorantsPresent`: a colorant name
  passes when it is `None`, Cyan, Magenta, Yellow or Black, a
  `/Colorants` key, or a name in `/Process` `/Components`.
- R-6.2.4.4-2 compares the alternate space and tint transform as veraPDF's
  `isEquivalentTo`: references followed, numbers by value, null-valued
  dictionary entries left out, streams by decoded data and dictionaries
  without Length, Filter and DecodeParms; a cycle compares by position.
  One violation per inconsistent name. A definition that cannot be
  decoded (or is larger than 4 MiB of data or 100 000 objects) leaves its
  name undecided.
- Corpus: only Isartor 6-2-3-4-t01-fail-a/b have spot spaces. fail-a's
  DeviceN `[/Cy /Ma /Ye /K]` has no attributes and fails -1, as in
  veraPDF.

### XMP packets in the rewrite (#22)

- Packets: every `/Type /Metadata /Subtype /XML` stream of the selected
  revision. veraPDF reads the Catalog's and any reached dictionary's
  `/Metadata`; an orphan metadata stream is read here too.
- Reading follows veraPDF's XMP parser: a strict pass honouring the XML
  declaration, then, if that is not well-formed, a lenient pass (stray UTF-8
  bytes as Windows-1252, control characters as spaces, declaration ignored).
  So invalid UTF-8 bytes alone do not fail R-6.6.2.1-5 (0.8 failed them; no
  corpus file has them). `XmpPacket::repaired` records the second pass.
- RDF problems are the XMP Toolkit's: duplicate properties (across
  `rdf:Description`s too), comments directly in `rdf:RDF`, `parseType`
  Literal/Collection, mismatched `rdf:about`, unqualified attributes.
- R-6.6.2.1-5 fails a packet that does not read or has no `rdf:RDF`
  (veraPDF's actual encoding is then null). Changed from 0.8 on two Isartor
  files, both `fail` files (explained in corpus-diff).
- R-6.6.2.1-2/-3 take the first `bytes=`/`encoding=` in the last `xpacket`
  instruction before `rdf:RDF`, as veraPDF's regular expression does.
- R-6.6.4-2..7 apply when the Catalog's packet has a property in the
  pdfaid namespace; `part` must parse as an integer 3. The prefix rules
  are not applicable when their property is absent (as 0.8; veraPDF passes).

### Extension schemas in the rewrite (#23)

- R-6.6.2.3.2-1 and R-6.6.2.3.3-1..18 read `pdfaExtension:schemas` from
  every packet's tree in `pdfa::rules::xmp_schemas`; verification only
  supplies the tree.
- Required fields (schema, namespaceURI, prefix; name, valueType, category,
  description; type, ...) fail when absent: veraPDF's prefix is then null.
  `property`, `valueType` and `field` lists are optional; Seq or Alt passes
  (veraPDF's "ordered"), and no prefix passes.
- Undefined fields: as veraPDF, the items of an object that is an array
  are its children and count as undefined.
- Defined value types, as veraPDF's ValidatorsContainer: names simplified
  (lower case, "open/closed choice of" dropped, a bare Bag/Seq/Alt means
  of Text, array prefixes stripped). A schema registered (it has a
  namespaceURI and a property array) knows the PDF/A-2/3 predefined types
  plus its own value types (simple ones, or structured ones with a
  namespace), and for non-Catalog packets the Catalog packet's types for
  the same namespace. An unregistered schema knows only the basic types.
- Isartor 6-7-8-t01-fail-a, t02-fail-d and t02-fail-k are about undefined
  properties and property types: R-6.6.2.3.1-1/2 (#24) catch them.

### 6.6.2.3.1 XMP properties (#24)

- Subjects: every top-level property of every packet except
  `pdfaExtension:schemas` (veraPDF's `XMPProperty`). Every packet is
  checked; veraPDF's cross-packet deduplication is not copied.
- Defined: in the XMP 2005 tables veraPDF registers for PDF/A-2 and -3
  (`xmp_predefined.rs`, generated from `XMPConstants`, closed-choice checks
  off, first registration wins), or by a registered extension schema of the
  same namespace in the packet itself or in the Catalog's packet. A
  property is registered only if its value type is known to its schema.
- Value type: the packet's own definition, else the Catalog packet's, else
  the predefined one. An undefined property has no type and fails
  R-6.6.2.3.1-2 as well (veraPDF: null).
- Checks as veraPDF's validators: Bag/Seq/Alt by array kind, lang alt is
  an Alt with an `xml:lang` item (or empty), Boolean `True|False`, Integer,
  Real, MIMEType and GPSCoordinate by their patterns, Date as XMPCore's
  ISO 8601 parser (out-of-range numbers are clamped, not rejected), struct
  fields in the type's namespace with known names, everything else any
  simple value. XPath values are read as text (veraPDF compiles them as
  Java XPath; no corpus file uses an XPath type).

### Font dictionaries in the rewrite (#25)

- Subjects: every font of a reachable resource dictionary (pages, Form
  XObjects, patterns, Type 3 glyphs, annotation appearances), used or not,
  plus each Type 0 font's first descendant CIDFont. veraPDF reaches fonts
  through `Tf`; the superset follows A011. Fonts only in AcroForm `/DR`
  are not reached.
- PDFont rules (R-6.2.11.2-1, -2, -3, -7) apply to every font and
  descendant; PDSimpleFont rules (-4..-6) to Type1, MMType1, TrueType and
  Type3 fonts that are not "standard" (veraPDF `isStandard`: a Type1 or
  MMType1 font named as one of the standard 14 without a FontFile or
  FontFile3 stream). Widths needs both FirstChar and LastChar.
- fontFileSubtype is the Subtype of the first of FontFile, FontFile2 and
  FontFile3 that is a stream; a non-name Subtype reads as none.
- R-6.2.11.3.3-1 (PDCMap) applies to Type 0 fonts with an Encoding: an
  embedded CMap stream passes, a name must be one of the 61 predefined
  CMaps, anything else fails (veraPDF's CMap name is then "").
- R-6.2.11.6-3: symbolic is Flags bit 3; veraPDF's Encoding is the name,
  or an encoding dictionary's BaseEncoding, so a dictionary without
  BaseEncoding passes.
- R-6.2.11.3.1-1 (#26): Identity-H/V pass. Otherwise the CMap's
  Registry, Ordering and Supplement come from veraPDF's
  `CharacterCollections` for a predefined name (the ISO 32000-1 column,
  e.g. UniJIS-UCS2-H is Adobe-Japan1-4), or from an embedded CMap's
  `/CIDSystemInfo` (a dictionary, or an array whose first item is one).
  The CIDFont side is the descendant's `/CIDSystemInfo`. Registry and
  Ordering must be present and equal, a missing Supplement counts as 0,
  and the CIDFont's Supplement must not exceed the CMap's.
- R-6.2.11.3.3-2/-3 (#27) apply to Type 0 fonts with an embedded CMap
  stream. The program is tokenized with the PDF lexer (not executed): the
  last `/WMode <integer> def` gives the program's WMode (0 if none, as
  veraPDF's user dictionary default), compared with the stream
  dictionary's `/WMode` (0 if absent). Data that cannot be decoded fails
  -2; an unsupported filter leaves the font facts incomplete. -3 checks the
  dictionary's `/UseCMap` (a name, or an embedded stream's CMapName, as
  veraPDF's PDReferencedCMap) and, beyond veraPDF, the program's `usecmap`
  operands (A025): each must be one of the predefined CMaps.
- TrueType programs (#28): the sfnt table directory and `cmap` encoding
  records are read for a TrueType font's FontFile2 or FontFile3 and a
  CIDFontType2 font's FontFile2 or OpenType FontFile3, the programs
  veraPDF reads with its TrueType parser. A program without `hhea` or
  `hmtx`, or with a truncated directory, does not parse (veraPDF's
  `containsFontFile` is false, and no TrueTypeFontProgram object exists).
- R-6.2.11.6-1/-4 (#28) apply to simple TrueType fonts whose program
  parsed; symbolic is the descriptor's Flags bit 3, nrCmaps the number of
  cmap encoding records. 6-1: symbolic, or more than one record when (3,0)
  is present, else at least one. 6-4: non-symbolic, exactly one record, or
  a (3,0) record.
- R-6.2.11.3.2-1 (#28) applies to descendant CIDFontType2 fonts: a
  CIDToGIDMap stream or `/Identity` passes, and so does a font whose
  program is absent or does not parse. A FontFile3 that is not OpenType
  (a CFF program StrictPDF does not read yet) leaves it Indeterminate.
- Font programs (#29): the descriptor's `program` is the stream veraPDF
  reads for the font's kind: Type 1 fonts `/FontFile`, else a Type1C or
  OpenType `/FontFile3`; TrueType `/FontFile2`, else `/FontFile3`;
  CIDFontType2 `/FontFile2`, else a CIDFontType0C or OpenType
  `/FontFile3`; CIDFontType0 a CIDFontType0C or OpenType `/FontFile3`.
  Type 1 programs parse when the eexec part (up to `cleartomark`) has a
  CharStrings dictionary; a glyph counts when its charstring sets a width
  (`hsbw`/`sbw`, through `callsubr`). CFF programs parse when the INDEXes,
  Top DICT, CharStrings, charset (and, CID-keyed, FDSelect and Font DICTs)
  read; OpenType CFF programs are found by their `CFF ` table. A
  CIDFontType2 whose CIDToGIDMap stream cannot be decoded has no program,
  as in veraPDF.
- R-6.2.11.4.2-1 (#29), PDF/A-2/3 semantics: for an embedded subset
  (`ABCDEF+`) Type 1 font with a `/CharSet` string, the CharSet names (read
  with the PDF lexer) number the program's glyphs or one fewer, and the
  two sets agree apart from `.notdef`.
- R-6.2.11.4.2-2 (#29): for an embedded subset CIDFont with a CIDSet
  stream, every non-zero CID of the program is in the CIDSet (first 16384
  bytes, high bit first) and every CIDSet bit from 1 names a glyph the
  program has. Program CIDs: the CFF charset; for TrueType, CIDs whose
  CIDToGIDMap stream GID is below numGlyphs, or with Identity (also by
  default) 0 up to numberOfHMetrics. A CIDSet that cannot be decoded fails.
  The PDF/A-1 pass file TWG A008 fails it: its CIDSet lists only CID 0,
  which PDF/A-1's used-glyphs check accepts.
- Text shows (#30): the content scan follows `Tf`, `Tr`, a `gs` whose
  ExtGState sets `/Font`, and `q`/`Q`, and records each (font, rendering
  mode) a text-showing operator (`Tj`, `TJ`, `'`, `"`) uses, per content
  stream. Each stream starts from the initial state: a form XObject,
  appearance stream or Type 3 glyph does not inherit the state of the
  content that paints it (veraPDF does), so text there without its own
  `Tf` is not attributed to a font.
- R-6.2.11.4.1-1 (#30): every font used for text in a rendering mode
  other than 3 that is not Type 3 or Type 0 has a program that parses
  (`containsFontFile`); for a Type 0 font its descendant CIDFont must.
  Fonts never used for text are not subjects, as in veraPDF. Corpus:
  all Isartor 6.3.2 and 6.3.4 fail files fail it.
- R-6.2.11.6-2 (#41): veraPDF's `differencesAreUnicodeCompliant` is true
  without an embedded program, false for one that does not parse or has
  no (3,1) cmap subtable, else true when every `/Differences` name is in
  the Adobe Glyph List. veraPDF's list adds `.notdef`; the rewrite counts
  it too. The list is Adobe's `glyphlist.txt` (AGL 2.0, BSD-3), generated
  into `content::glyph_list_names`. A `/Differences` key with a non-array
  value still counts as present (`knownKey`). Corpus: Isartor
  6-3-7-t01-fail-a fails (no Encoding).
- Glyph rules (#42): `content::glyphs` ports veraPDF's `GFGlyph` for
  one glyph per (font, code, rendering mode) that a text show uses. Text
  facts now keep the distinct strings each (font, mode) shows; simple
  fonts take one byte per code.
  - Name: the simple-font `Encoding` (MacRoman, MacExpert, WinAnsi tables,
    Differences; StandardEncoding only as BaseEncoding of a standard 14
    Type 1 font without a descriptor, from its metrics). A symbolic
    TrueType font ignores Encoding; a TrueType font then asks its program
    (" " for a symbolic font or one without Encoding, `.notdef` for an
    unmapped code; code 0 without a program is `.notdef`).
  - Presence and widths are unknown (pass) without a program that parses.
    TrueType: veraPDF's `TrueTypeFontProgram` (encoding array with
    `.notdef` replaced by StandardEncoding, (3,1) by AGL Unicode, (1,0)
    by Mac OS Roman code, then `post` names; symbolic: (3,0) under the
    sample code's high byte, then (1,0)); widths are hmtx advances x
    1000/unitsPerEm (2048 without `head`), with veraPDF's
    `getWidthWithCheck`. Code 0 always counts as present. Type 3: the
    CharProcs entry for the code's name; its width is `wx` of `d0`/`d1`,
    else MissingWidth or 0. Dictionary width: Widths[code - FirstChar],
    else MissingWidth, else 0.
  - veraPDF's tables are taken as they are: WinAnsi maps unused 0x81 etc.
    to `bullet`, and the standard Macintosh `post` name 0 is `notdef`
    (no dot), 13 is `CR`.
  - Type 1 fonts with an embedded program (#43), as veraPDF's
    `PDType1Font`: the glyph name from Encoding decides presence (a
    charstring other than `.notdef`) and width; without a name the
    program's own encoding does. Type 1 programs: the clear-text
    `/FontMatrix` and `/Encoding` (StandardEncoding, a literal array, or
    `n array` filled by `dup code /name put` and the usual `.notdef` for
    loop; entries left null are "") are read by pattern, not executed;
    widths are the `hsbw`/`sbw` widths, truncated to integers, scaled by
    a FontMatrix other than the default. Name-keyed CFF programs
    (`CFFType1FontProgram`): Standard, Expert or custom encodings (formats
    0 and 1, supplements through the charset's SIDs); a name is present
    when the charset has it, `.notdef` included, so a code a custom
    encoding leaves out (GID 0) counts as present; widths come from the
    Type 2 charstrings (the width operand before the first stem, mask,
    moveto or endchar, subroutines in line; else defaultWidthX; plus
    nominalWidthX; -1 + nominalWidthX for a charstring that cannot be
    read), scaled by a FontMatrix other than the default; an unknown name
    or GID takes the width of GID 0. A program width of -1 means
    MissingWidth, else 0.
  - Type 0 fonts (#44), as veraPDF's `PDType0Font`/`PDCIDFont`: codes
    come from the CMap's codespaces (`getCodeFromStream`: the first
    codespace a prefix falls in; a prefix none starts with gives code 0
    and skips the rest of the shortest codespace matched before; bytes
    past the end read as 0xFF), CIDs from its `cidrange`/`cidchar`
    mappings (the last defined first), then `notdefrange`/`notdefchar`,
    else 0. Identity-H and Identity-V are built in; embedded CMaps are
    read with veraPDF's list syntax (an entry of the wrong form leaves an
    empty CMap), and a `usecmap` or `/UseCMap` of Identity is applied.
    The name is `.notdef` whenever the program lacks the glyph (code 0
    still counts as present). Dictionary widths: `/W` (veraPDF's
    `CIDWArray`, including its skipping of malformed items), else `/DW`,
    else 1000; a program width of -1 means the same default. Programs:
    CIDFontType2 (TrueType) through CIDToGIDMap (identity unless a
    stream; present when the CMap maps the code, CID is not 0 and the
    GID is below maxp numGlyphs); CID-keyed CFF through its charset, with
    widths per Font DICT (FDSelect; a Font DICT without Private, or a
    Private DICT without Subrs, keeps the previous one's, as veraPDF
    does; Top DICT and Font DICT FontMatrix multiplied); name-keyed CFF
    under CIDFontType0 with CIDs as GIDs (CID 0 by the program's own
    encoding).
  - Not yet (Indeterminate): predefined CMaps other than Identity-H/V
    (veraPDF reads Adobe's CMap files), CMaps that use them or another
    embedded CMap, CID-keyed CFF programs in Type 1 fonts, CFF programs
    with Type 1 charstrings or an unknown CID charset format, OpenType
    CFF under TrueType and TrueType programs under Type 1.
  - Corpus: 4.1-2 fails Isartor 6-3-5-t01-fail-a to -d and TWG
    A007-pdfa2-fail-a (a CID above 65535, which no CFF charset holds);
    5-1 fails Isartor 6-3-5-t01-fail-b to -d, 6-3-6-t01-fail-a to -c and
    TWG A006-pdfa1-fail-a; 8-1 fails Isartor 6-3-5-t01-fail-a and -b and
    TWG A007-pdfa2-fail-a. Three files stay Indeterminate for glyphs
    (TWG A025-pdfa2 pass-a/fail-a use a predefined CMap through
    `usecmap`; Isartor 6-3-3-3-t01-fail-a uses UniJIS-UCS2-H).

## 5. Supplementary checks (not profile rules)

0.8 also had four failure-only checks with ISO clause ids. They never count
toward the 146 and can never produce a pass. The fourth, the inline-image
Interpolate check, became part of R-6.2.8-3 in #47 (veraPDF's
`PDInlineImage` is a `PDXImage`). The three below are not ported yet.

| Id | What fails | Notes |
|---|---|---|
| `ISO-19005-3:2012/6.2.8.3/jpx-embedded-icc-header` | Embedded JPX ICC profile with a device class or colour space prohibited by ISO 32000-1 Table 68 | Only one unambiguous METH 2/3 profile; no version cut-off |
| `ISO-19005-3:2012/6.6.2.1/page-metadata-stream-dictionary` | Page `/Metadata` stream without the required `/Type /Metadata /Subtype /XML` | Not the Catalog profile rule |
| `ISO-32000-1:2008/12.5.3/annotation-flags-reserved-bits` | Annotation `/F` ≥ 1024 | Values ≤ 1023 prove nothing; negative values unresolved |

The rewrite adds one more (#13). Its evidence is complete, so unlike those
above it passes when nothing changed:

| Id | What fails | Notes |
|---|---|---|
| `ISO-32000-1:2008/14.4/permanent-file-identifier` | The first `/ID` string of an update differs from the closest earlier revision that has a pair of strings | In 0.8 this was a trailer gate that stopped every later stage (DESIGN_RATIONALE §2.5); now a fact plus this check |

## 6. Open questions carried over

- §6.1.7.1 when `/Length` counts a final EOL and `endstream` follows directly
  (Isartor 6-1-7-t03): the rewrite (#14), like veraPDF and 0.8, treats the
  EOL as data, so R-6.1.7.1-2 fails and R-6.1.7.1-1 passes. A literal
  reading could fail R-6.1.7.1-1 instead.

- R-6.1.13-8 is reported not applicable when no content stream has a `q`
  (veraPDF has no `Op_q_gsave` object then; 0.8 did the same). R-6.2.2-1
  passes when every reached content stream was read and none has an
  undefined operator (#15).

- R-6.2.3-1 to -3 (#17) are not applicable when no output intent has a
  profile. A profile stream that is not a well-formed ICC profile (Isartor
  6-2-2-t02-fail-a) stays indeterminate, as in 0.8, when its 128-byte
  header is there. Since #49 a profile whose data does not decode or is
  shorter than the header (`OutputProfile::Unreadable`) fails R-6.2.3-1,
  as veraPDF's `ICCProfile` then has no device class; it still counts as
  an indirect stream for R-6.2.3-2, and as a PDF/A intent with no colour
  space for R-6.2.4.3-2..4 and R-6.2.10-2 (veraPDF 6-2-3-t01-fail-b). ICC version 4 passes (PDF/A-1 allowed only 2).

- R-6.2.4.3-2 to -4 (#18; 0.8 had none) compare each device colour use
  with the colour space of the first `GTS_PDFA1` output intent profile. A
  default colour space in the stream's own resources replaces the device
  space (A028); a default that is itself the device space does not. Uses
  are colour operators, `cs`/`CS`, painted images and shadings; spaces in
  resources that content never uses are not yet checked (A011/A015 may
  want them). R-6.2.4.2-1 checks the profiles of ICCBased spaces in use.

- §6.3 to §6.5 (#19) follow the veraPDF model where 0.8 was cautious: a
  missing or non-name Subtype fails R-6.3.1-1; a non-integer `/F` counts as
  absent (R-6.3.2-1 fails, R-6.3.2-2 passes); a Rect that is not four
  numbers is not zero-size; an `/AP` that is not a dictionary counts as
  absent; a button's normal appearance needs at least one stream-valued
  state. "AP == N" means the appearance dictionary's only key is `N`. The
  annotation rules and R-6.4.1-1 are not applicable without annotations
  (widgets); R-6.5.1-2 without Named actions; R-6.4.1-3 and R-6.4.2-1
  without an AcroForm. R-6.5.2-1/-2 and R-6.4.2-2 always apply (the
  document and its pages exist), as 0.8 decided them. `/AA` is checked by
  key presence (veraPDF `knownKey`), so `/AA null` fails. The supplementary
  reserved-flags check above is not ported yet.

- §6.8 to §6.11 (#20; 0.8 left §6.8 unsupported and §6.9 undecided)
  follow the veraPDF model. A file specification is any reachable
  `/Type /Filespec` dictionary plus every `/EmbeddedFiles` value; "associated"
  means an indirect file specification some reachable `/AF` array refers
  to (a direct one never is). F and UF must be strings; a non-name
  AFRelationship counts as absent. R-6.8-1 checks every stream of every
  `/EF` dictionary against veraPDF's `type/subtype` pattern
  (`[-\w+.]`, ASCII). R-6.9-x read `/D` and `/Configs` and are not
  applicable without them; `/Order` matches groups by `/Name`. R-6.10-1,
  -2 and R-6.11-1 always apply; `/Requirements` fails only as an array or
  dictionary, as veraPDF reads it.

- Whether the catalog `/Version` lower than the header downgrades the version
  (§7.5.2 vs Table 28).
- Exact maximum real value (TN0010 A019) and profile threshold for R-6.1.13-2.
  The rewrite (#16) compares the written decimal exactly with 3.403 × 10^38
  and 1.175 × 10^-38, as the profile states them.
- `/AFRelationship` vocabulary and file-spec vs stream `/Subtype` placement for
  MIME (R-6.8-*), beyond A027.
- `null` and missing-object semantics for optional entries (§7.3.9) in each
  rule's applicability.
- Signature owner discovery (`/Perms`, unreachable signatures, `/Reference`):
  see the reference's runtime assessment §"Normative Signature Scope".
