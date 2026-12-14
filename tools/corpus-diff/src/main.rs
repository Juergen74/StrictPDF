//! `STRICTPDF_CORPUS=<dir> cargo run --release -p corpus-diff`
//!
//! Prints the comparison with the 0.8.192 baseline and exits non-zero on a
//! regression or an unexplained change.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = std::env::var_os("STRICTPDF_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| corpus_diff::repo_root().join("tests/corpus"));
    let (baseline, explained) = corpus_diff::load_from_repo();
    let diff = corpus_diff::run(&root, &baseline, &explained);
    print!("{}", diff.render());
    let bad = diff.unexplained();
    if bad.is_empty() {
        ExitCode::SUCCESS
    } else {
        eprintln!("{} regression(s) or unexplained change(s)", bad.len());
        ExitCode::FAILURE
    }
}
