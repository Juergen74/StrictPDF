//! Corpus runs for the document layer: open every file whose physical
//! inventory is complete, resolve every object in effect in every revision,
//! and read the Catalog. Checks invariants (no panics, every in-use or
//! compressed entry resolves, spans stay inside the file) and prints a
//! summary. It is not an oracle.
//!
//! The curated set in `tests/corpus` runs by default. For the full corpus:
//! `STRICTPDF_CORPUS=<dir> cargo test -p strictpdf-document --test corpus -- --ignored --nocapture`

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use strictpdf_core::{RevisionId, WorkBudget};
use strictpdf_document::{
    BoxValue, CatalogType, Decoded, Document, OpenOptions, PageBox, PageTreeLimits, Resolution,
    RevisionPolicy,
};
use strictpdf_parser::{EntryKind, StructureLimits, build_inventory};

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

#[derive(Default)]
struct Summary {
    files: usize,
    opened: usize,
    revisions: usize,
    resolved: usize,
    outcomes: BTreeMap<String, usize>,
    streams: BTreeMap<String, usize>,
    trees: BTreeMap<String, usize>,
    pages: usize,
}

fn run(root: &Path) -> Summary {
    let mut files = Vec::new();
    pdfs(root, &mut files);
    assert!(!files.is_empty(), "no PDFs under {}", root.display());
    let limits = StructureLimits::default();
    let mut summary = Summary {
        files: files.len(),
        ..Summary::default()
    };
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let started = std::time::Instant::now();
        let Ok(inventory) = build_inventory(&bytes, limits) else {
            *summary
                .outcomes
                .entry("no inventory (parser)".into())
                .or_default() += 1;
            continue;
        };
        summary.opened += 1;
        let options = OpenOptions::default().with_limits(limits);
        for revision in 0..inventory.revisions.len() {
            summary.revisions += 1;
            let policy = RevisionPolicy::Exact(RevisionId(u32::try_from(revision).unwrap()));
            let document = Document::open(&bytes, &inventory, policy, options).unwrap();
            let mut budget = WorkBudget::unlimited();
            for entry in document.entries(&mut budget).unwrap().values() {
                if matches!(entry.entry.kind, EntryKind::Free { .. }) {
                    continue;
                }
                match document.resolve(entry.id(), &mut budget) {
                    Resolution::Object(object) => {
                        let span = object.origin.provenance().span.unwrap();
                        assert!(span.end <= bytes.len(), "{}", file.display());
                        summary.resolved += 1;
                    }
                    other => panic!("{}: {} -> {other:?}", file.display(), entry.id()),
                }
            }
            if revision + 1 < inventory.revisions.len() {
                continue;
            }
            for reference in document.stream_objects(&mut budget).unwrap() {
                let Resolution::Object(object) = document.resolve(reference, &mut budget) else {
                    panic!("{}: stream {reference} did not resolve", file.display());
                };
                let access = document.stream(&object, &mut budget).unwrap();
                let outcome = match document.decode(&access, &mut budget) {
                    Decoded::Data(data) if data.is_filtered() => "decoded".to_string(),
                    Decoded::Data(_) => "unfiltered".to_string(),
                    Decoded::Unsupported { feature } => format!("unsupported: {feature}"),
                    Decoded::Invalid { detail, .. } => format!("invalid: {detail}"),
                    Decoded::Incomplete(reason) => format!("incomplete: {reason:?}"),
                    _ => "other".to_string(),
                };
                *summary.streams.entry(outcome).or_default() += 1;
            }
            let tree = document.page_tree(PageTreeLimits::default(), &mut budget);
            summary.pages += tree.pages.len();
            let tree_outcome = if !tree.completeness.is_complete() {
                format!("incomplete: {:?}", tree.completeness)
            } else if tree.problems.is_empty() {
                "complete".to_string()
            } else {
                format!("complete with problems: {:?}", tree.problems)
            };
            *summary.trees.entry(tree_outcome).or_default() += 1;
            for page in 0..tree.pages.len() {
                match document.page_box(&tree, page, PageBox::MediaBox, &mut budget) {
                    BoxValue::Declared { .. } => {}
                    other => {
                        *summary
                            .trees
                            .entry(format!("page MediaBox {other:?}"))
                            .or_default() += 1;
                    }
                }
            }
            let outcome = match document.catalog(&mut budget) {
                Ok(catalog) => match catalog.kind {
                    CatalogType::Catalog => "catalog".to_string(),
                    other => format!("catalog with type {other:?}"),
                },
                Err(error) => format!("no catalog: {error:?}"),
            };
            let free_list = document.check_free_list(&mut budget);
            let outcome = if free_list.problems.is_empty() {
                outcome
            } else {
                format!("{outcome}, free-list problems")
            };
            let outcome = if document.is_encrypted() {
                format!("{outcome}, encrypted")
            } else {
                outcome
            };
            *summary.outcomes.entry(outcome).or_default() += 1;
        }
        // Everything here is linear; a slow file points at quadratic work.
        if started.elapsed().as_secs() >= 2 {
            println!("slow: {} {:?}", file.display(), started.elapsed());
        }
    }
    println!("{} files, {} opened", summary.files, summary.opened);
    for (outcome, count) in &summary.outcomes {
        println!("{count:5}  {outcome}");
    }
    for (outcome, count) in &summary.trees {
        println!("{count:5}  page tree {outcome}");
    }
    println!("{} pages", summary.pages);
    for (outcome, count) in &summary.streams {
        println!("{count:5}  stream {outcome}");
    }
    println!(
        "{} revisions, {} objects resolved",
        summary.revisions, summary.resolved
    );
    summary
}

#[test]
fn curated_corpus_documents() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus");
    let summary = run(&root);
    // Every file the parser fully inventories opens and has a Catalog.
    assert_eq!(summary.outcomes.get("catalog"), Some(&summary.opened));
}

#[test]
#[ignore = "needs STRICTPDF_CORPUS"]
fn full_corpus_documents() {
    let root = PathBuf::from(std::env::var("STRICTPDF_CORPUS").expect("set STRICTPDF_CORPUS"));
    run(&root);
}
