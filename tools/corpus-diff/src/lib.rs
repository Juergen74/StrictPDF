//! Corpus diff harness (MIGRATION_PLAN §5): runs `validate_pdfa3b` on every
//! PDF of a corpus and compares each implemented rule with the frozen 0.8.192
//! baseline in `tests/baseline/native-0.8.192.jsonl`.
//!
//! Per file and rule the result is one of:
//!
//! - **same**: the decision did not change (or neither version decided);
//! - **new-better**: 0.8 did not decide, the rewrite does;
//! - **regression**: 0.8 decided, the rewrite does not;
//! - **changed**: both decided, differently. Needs an explanation in
//!   `tools/corpus-diff/explained.txt`, otherwise it counts as a regression.
//!
//! The baseline is not an oracle: it is what 0.8 decided.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use strictpdf::{RuleOutcomeKind, validate_pdfa3b};

/// Outcomes by file (relative path) and rule id.
pub type Outcomes = BTreeMap<String, BTreeMap<String, String>>;

/// Reads the baseline: one JSON object per line with `"file"` and a
/// `"rules"` array of objects with `"id"` and `"outcome"`. The format is
/// fixed and machine-written, so a small scanner is enough and keeps the
/// harness free of dependencies.
///
/// 0.8 reported some rules once per object. Those are combined into one
/// outcome per file, as this crate reports them: any `Failed` wins, then
/// any undecided outcome, then `Passed`.
pub fn load_baseline(text: &str) -> Outcomes {
    let mut outcomes = Outcomes::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let file = string_after(line, "\"file\":").expect("baseline line without file");
        let mut rules = BTreeMap::new();
        let mut rest = line;
        while let Some(at) = rest.find("{\"id\":") {
            rest = &rest[at..];
            let id = string_after(rest, "\"id\":").expect("rule without id");
            let outcome = string_after(rest, "\"outcome\":").expect("rule without outcome");
            let combined = match rules.remove(&id) {
                Some(previous) => combine(previous, outcome),
                None => outcome,
            };
            rules.insert(id, combined);
            rest = &rest[1..];
        }
        outcomes.insert(file, rules);
    }
    outcomes
}

/// Two per-object outcomes of one rule as one per-file outcome.
fn combine(a: String, b: String) -> String {
    let rank = |o: &str| match o {
        "Failed" => 3,
        "Passed" => 1,
        "NotApplicable" => 0,
        _ => 2,
    };
    if rank(&b) > rank(&a) { b } else { a }
}

/// The JSON string value after `key` (no escapes beyond `\"` and `\\`).
fn string_after(text: &str, key: &str) -> Option<String> {
    let start = text.find(key)? + key.len();
    let rest = text[start..].trim_start().strip_prefix('"')?;
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(value),
            '\\' => value.push(chars.next()?),
            c => value.push(c),
        }
    }
    None
}

pub fn outcome_name(outcome: RuleOutcomeKind) -> &'static str {
    match outcome {
        RuleOutcomeKind::Passed => "Passed",
        RuleOutcomeKind::Failed => "Failed",
        RuleOutcomeKind::Indeterminate => "Indeterminate",
        RuleOutcomeKind::NotApplicable => "NotApplicable",
        _ => "Unsupported",
    }
}

fn decided(outcome: &str) -> bool {
    matches!(outcome, "Passed" | "Failed" | "NotApplicable")
}

/// How one rule's result moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Same,
    NewBetter,
    Regression,
    Changed,
}

pub fn classify(old: Option<&str>, new: &str) -> Change {
    let old = old.unwrap_or("Unsupported");
    match (decided(old), decided(new)) {
        (false, true) => Change::NewBetter,
        (true, false) => Change::Regression,
        (true, true) if old != new => Change::Changed,
        _ => Change::Same,
    }
}

/// Explanations for `changed` entries: lines `file | rule | reason`.
pub fn load_explained(text: &str) -> BTreeMap<(String, String), String> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|').map(str::trim);
            let file = parts.next()?.to_string();
            let rule = parts.next()?.to_string();
            let reason = parts.next()?.to_string();
            Some(((file, rule), reason))
        })
        .collect()
}

/// One file and rule whose result moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub rule: String,
    pub old: String,
    pub new: String,
    pub change: Change,
    pub explanation: Option<String>,
}

#[derive(Debug, Default)]
pub struct Diff {
    pub files: usize,
    /// Count per rule and change.
    pub counts: BTreeMap<(String, Change), usize>,
    /// New outcome counts per rule.
    pub outcomes: BTreeMap<(String, String), usize>,
    /// Everything that is not `Same`.
    pub entries: Vec<Entry>,
}

impl Diff {
    /// Regressions plus unexplained changes.
    pub fn unexplained(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                e.change == Change::Regression
                    || (e.change == Change::Changed && e.explanation.is_none())
            })
            .collect()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        writeln!(out, "{} files", self.files).unwrap();
        for ((rule, outcome), count) in &self.outcomes {
            writeln!(out, "{rule:14} {outcome:14} {count:5}").unwrap();
        }
        for ((rule, change), count) in &self.counts {
            writeln!(out, "{rule:14} {change:?}: {count}").unwrap();
        }
        for entry in &self.entries {
            if entry.change != Change::NewBetter {
                writeln!(
                    out,
                    "{:?} {} {}: {} -> {}{}",
                    entry.change,
                    entry.rule,
                    entry.file,
                    entry.old,
                    entry.new,
                    entry
                        .explanation
                        .as_deref()
                        .map(|e| format!(" ({e})"))
                        .unwrap_or_default()
                )
                .unwrap();
            }
        }
        out
    }
}

pub fn pdfs(dir: &Path, out: &mut Vec<PathBuf>) {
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

/// Runs every PDF under `root` that the baseline knows.
pub fn run(
    root: &Path,
    baseline: &Outcomes,
    explained: &BTreeMap<(String, String), String>,
) -> Diff {
    let mut files = Vec::new();
    pdfs(root, &mut files);
    let mut diff = Diff::default();
    for path in files {
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let Some(old) = baseline.get(&relative) else {
            continue;
        };
        diff.files += 1;
        let bytes = std::fs::read(&path).unwrap();
        let report = validate_pdfa3b(&bytes);
        for rule in &report.rules {
            let new = outcome_name(rule.outcome);
            let previous = old.get(&rule.rule_id).map(String::as_str);
            let change = classify(previous, new);
            *diff
                .outcomes
                .entry((rule.rule_id.clone(), new.to_string()))
                .or_default() += 1;
            *diff
                .counts
                .entry((rule.rule_id.clone(), change))
                .or_default() += 1;
            if change != Change::Same {
                diff.entries.push(Entry {
                    file: relative.clone(),
                    rule: rule.rule_id.clone(),
                    old: previous.unwrap_or("absent").to_string(),
                    new: new.to_string(),
                    change,
                    explanation: explained
                        .get(&(relative.clone(), rule.rule_id.clone()))
                        .cloned(),
                });
            }
        }
    }
    diff
}

/// The repository root (two levels above this crate).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Loads the baseline and explanations from the repository.
pub fn load_from_repo() -> (Outcomes, BTreeMap<(String, String), String>) {
    let root = repo_root();
    let baseline =
        std::fs::read_to_string(root.join("tests/baseline/native-0.8.192.jsonl")).unwrap();
    let explained =
        std::fs::read_to_string(root.join("tools/corpus-diff/explained.txt")).unwrap_or_default();
    (load_baseline(&baseline), load_explained(&explained))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_lines_are_read() {
        let text = r#"{"file":"a/b c.pdf","aggregate":"Incomplete","rules":[{"id":"R-1","outcome":"Passed","object":null},{"id":"R-2","outcome":"Indeterminate","reason":"x \"y\""}]}"#;
        let outcomes = load_baseline(text);
        let rules = &outcomes["a/b c.pdf"];
        assert_eq!(rules["R-1"], "Passed");
        assert_eq!(rules["R-2"], "Indeterminate");
    }

    #[test]
    fn per_object_outcomes_are_combined() {
        let text = r#"{"file":"f.pdf","rules":[{"id":"R-1","outcome":"Failed"},{"id":"R-1","outcome":"Passed"},{"id":"R-2","outcome":"Passed"},{"id":"R-2","outcome":"Indeterminate"},{"id":"R-3","outcome":"Passed"},{"id":"R-3","outcome":"Passed"}]}"#;
        let rules = &load_baseline(text)["f.pdf"];
        assert_eq!(rules["R-1"], "Failed");
        assert_eq!(rules["R-2"], "Indeterminate");
        assert_eq!(rules["R-3"], "Passed");
    }

    #[test]
    fn changes_are_classified() {
        assert_eq!(classify(Some("Passed"), "Passed"), Change::Same);
        assert_eq!(
            classify(Some("Indeterminate"), "Indeterminate"),
            Change::Same
        );
        assert_eq!(classify(Some("Indeterminate"), "Failed"), Change::NewBetter);
        assert_eq!(classify(None, "Passed"), Change::NewBetter);
        assert_eq!(
            classify(Some("Passed"), "Indeterminate"),
            Change::Regression
        );
        assert_eq!(classify(Some("Passed"), "Failed"), Change::Changed);
    }

    #[test]
    fn explanations_skip_comments() {
        let explained = load_explained("# note\na.pdf | R-1 | why\n\n");
        assert_eq!(explained[&("a.pdf".into(), "R-1".into())], "why");
    }
}
