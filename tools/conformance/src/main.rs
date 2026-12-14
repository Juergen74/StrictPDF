//! `STRICTPDF_VERAPDF_CORPUS=<veraPDF-corpus checkout> cargo run --release -p conformance`
//!
//! Prints how StrictPDF's verdicts compare with what the PDF_A-2b and
//! PDF_A-3b test file names expect, and exits non-zero when the result
//! differs from `tools/conformance/expected.txt`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(root) = std::env::var_os("STRICTPDF_VERAPDF_CORPUS").map(PathBuf::from) else {
        eprintln!("set STRICTPDF_VERAPDF_CORPUS to a veraPDF-corpus checkout");
        return ExitCode::FAILURE;
    };
    let expected = conformance::load_from_repo();
    let run = conformance::run(&root, &expected);
    print!("{}", run.render());
    if run.files == 0 {
        eprintln!(
            "no PDF_A-2b or PDF_A-3b test files under {}",
            root.display()
        );
        return ExitCode::FAILURE;
    }
    let bad = run.unexpected();
    if bad.is_empty() {
        ExitCode::SUCCESS
    } else {
        eprintln!("{} file(s) differ from expected.txt", bad.len());
        ExitCode::FAILURE
    }
}
