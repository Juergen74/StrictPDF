//! Report types.
//!
//! Every type here belongs to this crate. None is re-exported from an inner
//! crate, so the inner crates can change without changing this API.

use std::fmt;

/// An indirect object reference: object number and generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjRef {
    pub num: u32,
    pub generation: u16,
}

impl ObjRef {
    pub const fn new(num: u32, generation: u16) -> Self {
        Self { num, generation }
    }
}

impl fmt::Display for ObjRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} R", self.num, self.generation)
    }
}

/// A half-open byte range `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

impl ByteSpan {
    pub const fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }
}

impl fmt::Display for ByteSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// A span in the decoded data of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecodedSpan {
    /// The stream object.
    pub stream: ObjRef,
    pub span: ByteSpan,
}

/// The overall result of validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ValidationStatus {
    /// Every rule of the profile was decided in the file's favour.
    Compliant,
    /// At least one confirmed violation.
    NonCompliant,
    /// Neither could be established.
    Indeterminate,
}

impl fmt::Display for ValidationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Compliant => "compliant",
            Self::NonCompliant => "non-compliant",
            Self::Indeterminate => "indeterminate",
        })
    }
}

/// Where something is in the file, as far as known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct Location {
    pub object: Option<ObjRef>,
    /// Bytes in the file. For an object inside an object stream this is
    /// the whole container; `decoded` then gives the span in its data.
    pub span: Option<ByteSpan>,
    /// Bytes in a decoded stream: a content stream or an object stream.
    pub decoded: Option<DecodedSpan>,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(object) = self.object {
            parts.push(format!("object {object}"));
        }
        if let Some(span) = self.span {
            parts.push(format!("bytes {span}"));
        }
        if let Some(decoded) = self.decoded {
            parts.push(format!(
                "decoded bytes {} of {}",
                decoded.span, decoded.stream
            ));
        }
        if parts.is_empty() {
            f.write_str("unknown location")
        } else {
            f.write_str(&parts.join(", "))
        }
    }
}

/// A resource limit of [`crate::Limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Resource {
    /// [`crate::Limits::work`].
    Work,
    /// [`crate::Limits::decoded_bytes`].
    DecodedBytes,
    /// [`crate::Limits::retained_bytes`].
    RetainedBytes,
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Work => "work",
            Self::DecodedBytes => "decoded bytes",
            Self::RetainedBytes => "retained bytes",
        })
    }
}

/// Why something could not be decided.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reason {
    /// A configured limit was reached.
    LimitReached { resource: Resource },
    /// A structure cap of [`crate::Limits`] was reached, such as
    /// [`crate::Limits::revisions`]; `detail` says which.
    StructureLimit { detail: String },
    /// The file uses a feature StrictPDF does not support.
    Unsupported { feature: String },
    /// The file is malformed where the reader had to stop.
    Malformed { location: Location, detail: String },
    /// An object needed to decide could not be read.
    Unresolvable { object: ObjRef },
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitReached { resource } => write!(f, "{resource} limit reached"),
            Self::StructureLimit { detail } => write!(f, "structure limit reached: {detail}"),
            Self::Unsupported { feature } => write!(f, "unsupported: {feature}"),
            Self::Malformed { location, detail } => write!(f, "malformed at {location}: {detail}"),
            Self::Unresolvable { object } => write!(f, "object {object} could not be read"),
        }
    }
}

/// One confirmed violation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Finding {
    pub rule_id: String,
    /// The clause of ISO 19005 the rule checks, e.g. `6.2.4.3`.
    pub clause: String,
    /// What the rule requires.
    pub description: String,
    /// What was found in this file.
    pub message: String,
    pub location: Option<Location>,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.rule_id, self.clause, self.message)?;
        if let Some(location) = &self.location {
            write!(f, " [{location}]")?;
        }
        Ok(())
    }
}

/// A rule's outcome, without details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum RuleOutcome {
    Passed,
    Failed,
    Indeterminate,
    NotApplicable,
    /// The rule is not implemented.
    Unsupported,
}

impl fmt::Display for RuleOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Indeterminate => "indeterminate",
            Self::NotApplicable => "not applicable",
            Self::Unsupported => "unsupported",
        })
    }
}

/// One rule and its outcome.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RuleSummary {
    pub rule_id: String,
    pub clause: String,
    pub outcome: RuleOutcome,
    /// Why the rule is indeterminate, when it is.
    pub reason: Option<Reason>,
    /// A check of the standard that the profile does not contain. Its
    /// violations count like any other, but it is not part of [`Coverage`].
    pub supplementary: bool,
}

/// How much of the profile was decided. Counts only the profile's own
/// rules, not supplementary checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct Coverage {
    /// Rules in the profile.
    pub total_rules: usize,
    /// Rules of the profile StrictPDF evaluates.
    pub implemented: usize,
    pub passed: usize,
    pub failed: usize,
    pub indeterminate: usize,
    pub not_applicable: usize,
    pub unsupported: usize,
}

/// The result of validating one file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ValidationReport {
    /// The profile's name, e.g. `PDF/A-3b`.
    pub profile: String,
    pub status: ValidationStatus,
    /// Why the file could not be read completely, when it could not. Rules
    /// that needed the unread part are then indeterminate.
    pub parsing: Option<Reason>,
    /// Confirmed violations, in rule order.
    pub findings: Vec<Finding>,
    /// Every implemented rule and supplementary check, in evaluation order.
    pub rules: Vec<RuleSummary>,
    pub coverage: Coverage,
    /// The embedded files and Factur-X metadata; `None` unless asked for
    /// with [`crate::Validator::with_associated_files`].
    pub associated_files: Option<crate::AssociatedFiles>,
}

impl ValidationReport {
    /// True only when compliance has been established.
    pub fn is_compliant(&self) -> bool {
        self.status == ValidationStatus::Compliant
    }
}
