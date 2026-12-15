//! The diff against the 0.8.192 baseline must show no regression and no
//! unexplained change. The curated set in `tests/corpus` (filled by
//! `tools/fetch-test-corpus.sh`) runs by default; the full corpus with
//! `STRICTPDF_CORPUS=<dir> cargo test -p corpus-diff -- --ignored --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

fn check(root: PathBuf) -> corpus_diff::Diff {
    let (baseline, explained) = corpus_diff::load_from_repo();
    let diff = corpus_diff::run(&root, &baseline, &explained);
    println!("{}", diff.render());
    let bad = diff.unexplained();
    assert!(bad.is_empty(), "{bad:#?}");
    diff
}

#[test]
fn curated_corpus_has_no_regressions() {
    let root = corpus_diff::repo_root().join("tests/corpus");
    assert!(
        root.is_dir(),
        "tests/corpus is missing: run tools/fetch-test-corpus.sh"
    );
    let diff = check(root);
    assert_eq!(diff.files, 33);
}

#[test]
#[ignore = "needs STRICTPDF_CORPUS"]
fn full_corpus_has_no_regressions() {
    check(PathBuf::from(
        std::env::var("STRICTPDF_CORPUS").expect("set STRICTPDF_CORPUS"),
    ));
}
