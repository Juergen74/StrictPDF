//! Conformance harness: runs `validate_pdfa3b` on the veraPDF corpus test
//! files for PDF/A-2b and PDF/A-3b and compares each verdict with what the
//! file name expects.
//!
//! veraPDF names its test files `veraPDF test suite <clause>-t<nn>-<pass|fail>-<x>.pdf`,
//! with the clause written with dashes (`6-2-10` is clause 6.2.10). A `fail`
//! file violates that clause and nothing else; a `pass` file conforms. The
//! PDF/A-3b profile shares the PDF/A-2b rules (only clause 6.8 differs), so
//! both folders test our rules. The test number is *not* the rule number,
//! so a fail file counts as caught when any rule of its clause fails.
//!
//! PDF_A-2b files identify themselves as part 2, which R-6.6.4-2 (`part`
//! is 3) rightly rejects. That rule is ignored for them when every
//! violation it reports is `part` 2; a missing or other part still counts.
//!
//! Every file whose verdict is not the expected one needs a line in
//! `tools/conformance/expected.txt`. The run fails when a verdict differs
//! from that file, in either direction, so the list stays exact.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use strictpdf::{RuleOutcomeKind, validate_pdfa3b};

/// The corpus folders this harness reads.
pub const FOLDERS: [&str; 2] = ["PDF_A-2b", "PDF_A-3b"];

/// What a test file name says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestName {
    /// Dotted clause, e.g. `6.2.10`.
    pub clause: String,
    pub test: u32,
    pub expect_pass: bool,
}

/// Reads `veraPDF test suite 6-2-10-t01-fail-a.pdf`.
pub fn parse_name(file_name: &str) -> Option<TestName> {
    let stem = file_name.strip_suffix(".pdf")?;
    let rest = stem.strip_prefix("veraPDF test suite ")?;
    let (head, _variant) = rest.rsplit_once('-')?;
    let (head, expectation) = head.rsplit_once('-')?;
    let expect_pass = match expectation {
        "pass" => true,
        "fail" => false,
        _ => return None,
    };
    let (clause, test) = head.rsplit_once("-t")?;
    let test = test.parse().ok()?;
    if clause.is_empty() || !clause.split('-').all(|p| p.parse::<u32>().is_ok()) {
        return None;
    }
    Some(TestName {
        clause: clause.replace('-', "."),
        test,
        expect_pass,
    })
}

/// How a file's report compares with its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Verdict {
    /// A fail file, and a rule of its clause failed. Expected.
    Caught,
    /// A pass file with no failed and no undecided rule. Expected.
    Clean,
    /// A fail file that fails only rules of other clauses.
    CaughtElsewhere,
    /// A fail file with nothing failed and nothing undecided.
    Missed,
    /// A pass file with a failed rule.
    FalseFailure,
    /// Not decided: an undecided rule of the file's clause (fail files with
    /// no failure there) or any undecided rule (pass files).
    Undecided,
}

impl Verdict {
    pub fn is_expected(self) -> bool {
        matches!(self, Self::Caught | Self::Clean)
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "Caught" => Self::Caught,
            "Clean" => Self::Clean,
            "CaughtElsewhere" => Self::CaughtElsewhere,
            "Missed" => Self::Missed,
            "FalseFailure" => Self::FalseFailure,
            "Undecided" => Self::Undecided,
            _ => return None,
        })
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// The clause of a profile rule id: `R-6.2.4.3-1` is `6.2.4.3`.
pub fn rule_clause(rule: &str) -> Option<&str> {
    rule.strip_prefix("R-")?
        .rsplit_once('-')
        .map(|(clause, _)| clause)
}

/// True when `rule` tests `clause`: the rule's clause is the test's clause,
/// one of its sub-clauses, or a clause containing it. The corpus folders
/// split some clauses further than the profile does (tests in 6.2.9.1 are
/// checked by `R-6.2.9-1`), and the profile splits others further than the
/// folders (tests in 6.2.4 by `R-6.2.4.3-1`).
pub fn in_clause(rule: &str, clause: &str) -> bool {
    let Some(rule_clause) = rule_clause(rule) else {
        return false;
    };
    let within = |outer: &str, inner: &str| {
        inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    within(clause, rule_clause) || within(rule_clause, clause)
}

/// The verdict for one file, from the ids of its failed and undecided
/// normative rules (supplementary `ISO-` checks already removed).
pub fn classify(name: &TestName, failed: &[&str], undecided: &[&str]) -> Verdict {
    if name.expect_pass {
        return if !failed.is_empty() {
            Verdict::FalseFailure
        } else if !undecided.is_empty() {
            Verdict::Undecided
        } else {
            Verdict::Clean
        };
    }
    if failed.iter().any(|r| in_clause(r, &name.clause)) {
        Verdict::Caught
    } else if undecided.iter().any(|r| in_clause(r, &name.clause)) {
        Verdict::Undecided
    } else if !failed.is_empty() {
        Verdict::CaughtElsewhere
    } else if !undecided.is_empty() {
        Verdict::Undecided
    } else {
        Verdict::Missed
    }
}

/// `expected.txt`: lines `file | verdict | why`, file relative to the
/// corpus root.
pub fn load_expected(text: &str) -> BTreeMap<String, (Verdict, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut parts = line.splitn(3, '|').map(str::trim);
            let file = parts.next().unwrap().to_string();
            let verdict = parts
                .next()
                .and_then(Verdict::parse)
                .unwrap_or_else(|| panic!("bad verdict in expected.txt: {line}"));
            let why = parts.next().unwrap_or_default().to_string();
            (file, (verdict, why))
        })
        .collect()
}

/// One file's result.
#[derive(Debug, Clone)]
pub struct FileResult {
    pub file: String,
    pub clause: String,
    pub verdict: Verdict,
    /// The verdict `expected.txt` records, or the name's expectation.
    pub expected: Verdict,
    pub failed: Vec<String>,
    pub undecided: Vec<String>,
}

impl FileResult {
    pub fn is_unexpected(&self) -> bool {
        self.verdict != self.expected
    }
}

#[derive(Debug, Default)]
pub struct Run {
    pub files: usize,
    /// Files per folder and verdict.
    pub counts: BTreeMap<(String, Verdict), usize>,
    pub results: Vec<FileResult>,
}

impl Run {
    /// Files whose verdict differs from `expected.txt`.
    pub fn unexpected(&self) -> Vec<&FileResult> {
        self.results.iter().filter(|r| r.is_unexpected()).collect()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        writeln!(out, "{} files", self.files).unwrap();
        for ((folder, verdict), count) in &self.counts {
            writeln!(out, "{folder:9} {verdict:16} {count:5}").unwrap();
        }
        let mut per_clause: BTreeMap<(&str, Verdict), usize> = BTreeMap::new();
        for r in self.results.iter().filter(|r| !r.verdict.is_expected()) {
            *per_clause.entry((&r.clause, r.verdict)).or_default() += 1;
        }
        if !per_clause.is_empty() {
            writeln!(out, "\nDeviations by clause:").unwrap();
            for ((clause, verdict), count) in per_clause {
                writeln!(out, "  {clause:12} {verdict:16} {count:4}").unwrap();
            }
        }
        let unexpected = self.unexpected();
        if !unexpected.is_empty() {
            writeln!(out, "\nNot as in expected.txt:").unwrap();
        }
        for r in unexpected {
            let hint = if r.verdict.is_expected() {
                " (fixed: remove its line from expected.txt)"
            } else {
                ""
            };
            writeln!(
                out,
                "  {} | {} | was {}{hint}; failed [{}]; undecided [{}]",
                r.file,
                r.verdict,
                r.expected,
                short(&r.failed),
                short(&r.undecided)
            )
            .unwrap();
        }
        out
    }
}

/// At most six ids, then how many more.
fn short(ids: &[String]) -> String {
    let mut text = ids.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
    if ids.len() > 6 {
        write!(text, ", +{} more", ids.len() - 6).unwrap();
    }
    text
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

/// Runs every test file of [`FOLDERS`] under `root`.
pub fn run(root: &Path, expected: &BTreeMap<String, (Verdict, String)>) -> Run {
    let mut run = Run::default();
    for folder in FOLDERS {
        let mut files = Vec::new();
        pdfs(&root.join(folder), &mut files);
        for path in files {
            let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
            let Some(name) = parse_name(&file_name) else {
                continue;
            };
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let report = validate_pdfa3b(&std::fs::read(&path).unwrap());
            let ignore_part = folder == "PDF_A-2b"
                && report
                    .findings
                    .iter()
                    .filter(|f| f.rule_id == "R-6.6.4-2")
                    .all(|f| f.description.contains("pdfaid:part is 2)"));
            let normative = |kind: RuleOutcomeKind| -> Vec<String> {
                report
                    .rules
                    .iter()
                    .filter(|r| r.outcome == kind && r.rule_id.starts_with("R-"))
                    .filter(|r| !(ignore_part && r.rule_id == "R-6.6.4-2"))
                    .map(|r| r.rule_id.clone())
                    .collect()
            };
            let failed = normative(RuleOutcomeKind::Failed);
            let undecided = normative(RuleOutcomeKind::Indeterminate);
            let verdict = classify(
                &name,
                &failed.iter().map(String::as_str).collect::<Vec<_>>(),
                &undecided.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            let expected = expected.get(&relative).map_or(
                if name.expect_pass {
                    Verdict::Clean
                } else {
                    Verdict::Caught
                },
                |(v, _)| *v,
            );
            run.files += 1;
            *run.counts.entry((folder.to_string(), verdict)).or_default() += 1;
            run.results.push(FileResult {
                file: relative,
                clause: name.clause,
                verdict,
                expected,
                failed,
                undecided,
            });
        }
    }
    run
}

/// The repository root (two levels above this crate).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Loads `tools/conformance/expected.txt`.
pub fn load_from_repo() -> BTreeMap<String, (Verdict, String)> {
    let text = std::fs::read_to_string(repo_root().join("tools/conformance/expected.txt"))
        .unwrap_or_default();
    load_expected(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(clause: &str, pass: bool) -> TestName {
        TestName {
            clause: clause.to_string(),
            test: 1,
            expect_pass: pass,
        }
    }

    #[test]
    fn names_are_read() {
        assert_eq!(
            parse_name("veraPDF test suite 6-2-10-t01-fail-a.pdf"),
            Some(TestName {
                clause: "6.2.10".into(),
                test: 1,
                expect_pass: false
            })
        );
        assert_eq!(
            parse_name("veraPDF test suite 6-6-2-3-1-t02-pass-z.pdf"),
            Some(TestName {
                clause: "6.6.2.3.1".into(),
                test: 2,
                expect_pass: true
            })
        );
        assert_eq!(parse_name("isartor-6-1-2-t01-fail-a.pdf"), None);
        assert_eq!(parse_name("veraPDF test suite 6-1-2-t01-odd-a.pdf"), None);
    }

    #[test]
    fn clause_membership() {
        assert!(in_clause("R-6.2.10-3", "6.2.10"));
        assert!(in_clause("R-6.2.4.3-1", "6.2.4"));
        assert!(in_clause("R-6.2.9-1", "6.2.9.1"));
        assert!(!in_clause("R-6.2.4.3-2", "6.2.4.4"));
        assert!(!in_clause("R-6.2.1-1", "6.2.10"));
        assert!(!in_clause("R-6.2.10-1", "6.2.1"));
        assert!(!in_clause("ISO-19005-3:2012/6.2.10", "6.2.10"));
    }

    #[test]
    fn verdicts() {
        let fail = name("6.2.10", false);
        assert_eq!(classify(&fail, &["R-6.2.10-1"], &[]), Verdict::Caught);
        assert_eq!(
            classify(&fail, &["R-6.2.4.3-4"], &["R-6.2.10-2"]),
            Verdict::Undecided
        );
        assert_eq!(
            classify(&fail, &["R-6.2.4.3-4"], &["R-6.1.3-1"]),
            Verdict::CaughtElsewhere
        );
        assert_eq!(classify(&fail, &[], &["R-6.1.3-1"]), Verdict::Undecided);
        assert_eq!(classify(&fail, &[], &[]), Verdict::Missed);
        let pass = name("6.2.10", true);
        assert_eq!(classify(&pass, &[], &[]), Verdict::Clean);
        assert_eq!(classify(&pass, &[], &["R-6.1.3-1"]), Verdict::Undecided);
        assert_eq!(
            classify(&pass, &["R-6.1.3-1"], &["R-6.1.3-1"]),
            Verdict::FalseFailure
        );
    }

    #[test]
    fn expected_lines() {
        let text = "# comment\n\na/b c.pdf | Missed | not yet\nd.pdf|Undecided|x | y\n";
        let expected = load_expected(text);
        assert_eq!(expected["a/b c.pdf"], (Verdict::Missed, "not yet".into()));
        assert_eq!(expected["d.pdf"].1, "x | y");
    }
}
