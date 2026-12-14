//! Corpus smoke test: runs the structure parser over every PDF below
//! `STRICTPDF_CORPUS` and checks that nothing panics and every reported
//! offset stays inside its file. Prints a summary; it is not an oracle.
//!
//! `STRICTPDF_CORPUS=<dir> cargo test -p strictpdf-parser --test corpus -- --ignored --nocapture`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use strictpdf_parser::{
    EntryCheck, StructureLimits, parse_final_xref_section, parse_header, verify_entries,
};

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
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let header = parse_header(&bytes);
        let outcome = match parse_final_xref_section(&bytes, limits) {
            Err(error) => {
                assert!(error.offset <= bytes.len(), "{}: {error:?}", file.display());
                format!("error {:?}", error.kind)
            }
            Ok(section) => {
                assert!(section.span.end <= bytes.len());
                if let Ok(checks) = verify_entries(&bytes, &section, limits) {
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
}
