//! Corpus smoke test: runs the structure parser over every PDF below
//! `STRICTPDF_CORPUS` and checks that nothing panics and every reported
//! offset stays inside its file. Prints a summary; it is not an oracle.
//!
//! `STRICTPDF_CORPUS=<dir> cargo test -p strictpdf-parser --test corpus -- --ignored --nocapture`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use strictpdf_core::{Limits, WorkBudget};

use strictpdf_parser::{
    EntryCheck, EntryKind, ObjectParse, StructureLimits, SyntaxErrorKind, XrefStream,
    build_inventory, parse_companion_xref_stream, parse_final_xref_section, parse_footer,
    parse_header, parse_indirect_object, parse_object_stream, parse_xref_stream, verify_entries,
};

/// Parses every object stream the xref stream refers to and checks that each
/// compressed entry names a member with the right number. Returns
/// (members found, entries matched, object streams that failed).
fn check_object_streams(
    bytes: &[u8],
    xref: &XrefStream,
    limits: StructureLimits,
) -> (usize, usize, usize) {
    let mut streams = BTreeMap::new();
    let (mut members, mut matched, mut failed) = (0, 0, 0);
    for entry in &xref.entries {
        let EntryKind::Compressed { stream, index } = entry.kind else {
            continue;
        };
        let parsed = streams.entry(stream).or_insert_with(|| {
            let offset = xref.entries.iter().find_map(|e| match e.kind {
                EntryKind::InUse { offset } if e.object == stream => Some(offset),
                _ => None,
            })?;
            let Ok(ObjectParse::Complete(object)) = parse_indirect_object(bytes, offset, limits)
            else {
                return None;
            };
            match parse_object_stream(bytes, &object, limits, &mut WorkBudget::unlimited()) {
                Ok(parsed) => {
                    for member in &parsed.members {
                        assert!(member.span.end <= parsed.data.len());
                        assert!(member.value_span.end <= member.span.end);
                    }
                    Some(parsed)
                }
                Err(error) => {
                    assert!(error.offset <= bytes.len());
                    None
                }
            }
        });
        match parsed {
            Some(parsed) => {
                if parsed
                    .member(index)
                    .is_some_and(|m| m.number == entry.object)
                {
                    matched += 1;
                }
            }
            None => failed += 1,
        }
    }
    for parsed in streams.values().flatten() {
        members += parsed.members.len();
    }
    (members, matched, failed)
}

fn pdfs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            pdfs(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "needs STRICTPDF_CORPUS"]
fn corpus_structure_smoke() {
    let root = PathBuf::from(std::env::var("STRICTPDF_CORPUS").expect("set STRICTPDF_CORPUS"));
    let mut files = Vec::new();
    pdfs(&root, &mut files);
    assert!(!files.is_empty(), "no PDFs under {}", root.display());
    let limits = StructureLimits::default();
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let (mut verified, mut failed, mut incomplete) = (0usize, 0usize, 0usize);
    let (mut members, mut matched, mut unmatched) = (0usize, 0usize, 0usize);
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let header = parse_header(&bytes);
        let outcome = match parse_final_xref_section(&bytes, limits) {
            Err(error)
                if error.kind == SyntaxErrorKind::UnsupportedSyntax
                    && error.detail.contains("not a classic xref") =>
            {
                let footer = parse_footer(&bytes, limits.footer_bytes).unwrap();
                match parse_xref_stream(
                    &bytes,
                    footer.xref_offset,
                    limits,
                    &mut WorkBudget::unlimited(),
                ) {
                    Err(error) => {
                        assert!(error.offset <= bytes.len(), "{}: {error:?}", file.display());
                        format!("xref stream error {:?}: {}", error.kind, error.detail)
                    }
                    Ok(xref) => {
                        let (m, ok, bad) = check_object_streams(&bytes, &xref, limits);
                        members += m;
                        matched += ok;
                        unmatched += bad;
                        format!(
                            "xref stream{}{}",
                            if xref.filtered { ", filtered" } else { "" },
                            if xref.is_update() { ", update" } else { "" }
                        )
                    }
                }
            }
            Err(error) => {
                assert!(error.offset <= bytes.len(), "{}: {error:?}", file.display());
                format!("error {:?}", error.kind)
            }
            Ok(section) => {
                assert!(section.span.end <= bytes.len());
                if let Ok(checks) = verify_entries(
                    &bytes,
                    &section,
                    limits,
                    &mut WorkBudget::new(Limits::default()),
                ) {
                    for (_, check) in checks {
                        match check {
                            EntryCheck::Verified { span } => {
                                assert!(span.end <= bytes.len());
                                verified += 1;
                            }
                            EntryCheck::Failed(e) => {
                                assert!(e.offset <= bytes.len());
                                failed += 1;
                            }
                            EntryCheck::Incomplete => incomplete += 1,
                            EntryCheck::Free => {}
                        }
                    }
                }
                if let Some(offset) = section.xref_stm.and_then(|o| usize::try_from(o).ok()) {
                    let outcome = match parse_companion_xref_stream(
                        &bytes,
                        offset,
                        limits,
                        &mut WorkBudget::unlimited(),
                    ) {
                        Ok(xref) => {
                            let (m, ok, bad) = check_object_streams(&bytes, &xref, limits);
                            members += m;
                            matched += ok;
                            unmatched += bad;
                            format!("ok, {} entries", xref.entries.len())
                        }
                        Err(error) => {
                            assert!(error.offset <= bytes.len());
                            format!("{:?}: {}", error.kind, error.detail)
                        }
                    };
                    println!("{}: XRefStm {outcome}", file.display());
                }
                if section.is_update() {
                    "classic, update section".to_string()
                } else {
                    "classic, single section".to_string()
                }
            }
        };
        let key = format!(
            "header {}: {outcome}",
            if header.is_ok() { "ok" } else { "bad" }
        );
        *outcomes.entry(key).or_default() += 1;
    }
    println!("{} files", files.len());
    for (outcome, count) in &outcomes {
        println!("{count:5}  {outcome}");
    }
    println!("entries: {verified} verified, {failed} failed, {incomplete} incomplete");
    println!(
        "object streams: {members} members, {matched} compressed entries matched, {unmatched} in failed streams"
    );
}

#[test]
#[ignore = "needs STRICTPDF_CORPUS"]
fn corpus_inventory_smoke() {
    let root = PathBuf::from(std::env::var("STRICTPDF_CORPUS").expect("set STRICTPDF_CORPUS"));
    let mut files = Vec::new();
    pdfs(&root, &mut files);
    let limits = StructureLimits::default();
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let (mut objects, mut compressed, mut revisions) = (0usize, 0usize, 0usize);
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let outcome = match build_inventory(&bytes, limits, &mut WorkBudget::unlimited()) {
            Ok(inventory) => {
                let mut end = 0;
                for region in &inventory.regions {
                    assert_eq!(region.span.start, end, "{}", file.display());
                    end = region.span.end;
                }
                assert_eq!(end, bytes.len(), "{}", file.display());
                objects += inventory.objects.len();
                compressed += inventory.compressed.len();
                revisions += inventory.revisions.len();
                format!("complete, {} revision(s)", inventory.revisions.len().min(3))
            }
            Err(error) => {
                assert!(error.offset <= bytes.len(), "{}: {error:?}", file.display());
                let class = if error.is_inconclusive() {
                    "inconclusive"
                } else {
                    "invalid"
                };
                format!("{class} {:?}: {}", error.kind, error.detail)
            }
        };
        *outcomes.entry(outcome).or_default() += 1;
    }
    println!("{} files", files.len());
    for (outcome, count) in &outcomes {
        println!("{count:5}  {outcome}");
    }
    println!("{revisions} revisions, {objects} objects, {compressed} compressed members");
}
