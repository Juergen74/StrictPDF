//! Mechanical enforcement of the layering in `docs/ARCHITECTURE.md` section 4.
//!
//! Every StrictPDF crate may depend only on crates *below* it in [`LAYERS`].
//! No package whose name starts with `pdfcraft` may appear in `Cargo.lock`.
//! Deliberately dependency-free so it can never itself pull anything in.

use std::fs;
use std::path::Path;

/// Bottom to top. A crate may depend on any crate with a lower index.
pub const LAYERS: &[&str] = &[
    "strictpdf-core",
    "strictpdf-filters",
    "strictpdf-parser",
    "strictpdf-document",
    "strictpdf-verification",
    "strictpdf-pdfa",
    "strictpdf",
];

/// Package-name prefixes that must never appear anywhere in the lockfile.
pub const BANNED_PREFIXES: &[&str] = &["pdfcraft"];

/// Returns every rule violation found under the workspace `root`.
pub fn check(root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, name) in LAYERS.iter().enumerate() {
        let manifest = root.join("crates").join(name).join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            problems.push(format!("{name}: cannot read {}", manifest.display()));
            continue;
        };
        for dep in dependency_names(&text) {
            for prefix in BANNED_PREFIXES {
                if dep.starts_with(prefix) {
                    problems.push(format!("{name}: banned dependency `{dep}`"));
                }
            }
            if let Some(dep_index) = LAYERS.iter().position(|layer| *layer == dep)
                && dep_index >= index
            {
                problems.push(format!(
                    "{name}: depends on `{dep}`, which is not below it in the layer order"
                ));
            }
        }
    }
    match fs::read_to_string(root.join("Cargo.lock")) {
        Ok(lock) => {
            for line in lock.lines() {
                if let Some(package) = line
                    .strip_prefix("name = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
                {
                    for prefix in BANNED_PREFIXES {
                        if package.starts_with(prefix) {
                            problems.push(format!("Cargo.lock: banned package `{package}`"));
                        }
                    }
                }
            }
        }
        Err(error) => problems.push(format!("Cargo.lock: cannot read ({error})")),
    }
    problems
}

/// Names declared in any `[*dependencies]` table of a manifest, including
/// target-specific tables and the `[dependencies.name]` form.
fn dependency_names(manifest: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_table = false;
    for raw in manifest.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            let header = header.trim();
            let parts: Vec<&str> = header.split('.').collect();
            if let Some(position) = parts.iter().position(|p| p.ends_with("dependencies")) {
                if let Some(name) = parts.get(position + 1) {
                    names.push(name.trim_matches('"').to_string());
                    in_table = false;
                } else {
                    in_table = true;
                }
            } else {
                in_table = false;
            }
            continue;
        }
        if in_table && let Some((key, _)) = line.split_once('=') {
            let key = key.trim();
            let key = key.split('.').next().unwrap_or(key);
            names.push(key.trim_matches('"').to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_respects_layering_and_bans() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let problems = check(&root);
        assert!(
            problems.is_empty(),
            "layer violations:\n{}",
            problems.join("\n")
        );
    }

    #[test]
    fn detects_upward_and_banned_dependencies() {
        let manifest = "[dependencies]\nstrictpdf-pdfa.workspace = true\n\
                        [dev-dependencies.pdfcraft-cos]\npath = \"x\"\n\
                        [target.'cfg(unix)'.build-dependencies]\nfoo = \"1\"\n";
        assert_eq!(
            dependency_names(manifest),
            ["strictpdf-pdfa", "pdfcraft-cos", "foo"]
        );
    }
}
