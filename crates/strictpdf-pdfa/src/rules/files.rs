//! ISO 19005-3 §6.8: embedded and associated files.

use strictpdf_verification::{EvidenceRequest, FactKind, FileSpecFact, NameEntry};

use super::each;

const SPECS: EvidenceRequest = EvidenceRequest::of(FactKind::FileSpecifications);

fn subject(spec: &FileSpecFact) -> String {
    match spec.object {
        Some(o) => format!("file specification {} {}", o.num, o.generation),
        None => "a direct file specification".to_owned(),
    }
}

/// veraPDF's `/^[-\w+\.]+\/[-\w+\.]+$/`: a MIME type `type/subtype`.
fn is_mime_type(name: &[u8]) -> bool {
    let part = |p: &[u8]| {
        !p.is_empty()
            && p.iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
    };
    let mut parts = name.splitn(2, |&b| b == b'/');
    match (parts.next(), parts.next()) {
        (Some(kind), Some(sub)) => part(kind) && part(sub),
        _ => false,
    }
}

rule!(
    /// R-6.8-1: an embedded file's `/Subtype` is a MIME type.
    EmbeddedFileMimeType,
    "R-6.8-1",
    "6.8",
    "An embedded file stream has a Subtype that is a MIME media type.",
    EvidenceRequest::of(FactKind::EmbeddedFiles),
    |evidence| each(evidence.embedded_files.as_ref(), |f| {
        let valid = matches!(&f.subtype, NameEntry::Name(n) if is_mime_type(n));
        (!valid).then(|| {
            let found = match &f.subtype {
                NameEntry::Name(n) => format!("/{}", String::from_utf8_lossy(n)),
                NameEntry::Absent => "absent".to_owned(),
                _ => "not a name".to_owned(),
            };
            format!(
                "embedded file {} {}: Subtype is {found}",
                f.stream.num, f.stream.generation
            )
        })
    })
);

rule!(
    /// R-6.8-2: a file specification with `/EF` has `/F` and `/UF`.
    FileNames,
    "R-6.8-2",
    "6.8",
    "A file specification with an EF entry has F and UF entries.",
    SPECS,
    |evidence| each(evidence.file_specifications.as_ref(), |s| {
        let missing = match (s.has_file_name, s.has_unicode_file_name) {
            (true, true) => return None,
            (false, true) => "F",
            (true, false) => "UF",
            (false, false) => "F and UF",
        };
        s.has_embedded_file
            .then(|| format!("{} has EF but no string {missing}", subject(s)))
    })
);

rule!(
    /// R-6.8-3: every file specification has `/AFRelationship`.
    Relationship,
    "R-6.8-3",
    "6.8",
    "A file specification has an AFRelationship entry.",
    SPECS,
    |evidence| each(evidence.file_specifications.as_ref(), |s| {
        (!matches!(s.relationship, NameEntry::Name(_)))
            .then(|| format!("{} has no AFRelationship name", subject(s)))
    })
);

rule!(
    /// R-6.8-4: every file specification is an associated file.
    Associated,
    "R-6.8-4",
    "6.8",
    "A file specification is referred to by an AF array (an associated file).",
    SPECS,
    |evidence| each(evidence.file_specifications.as_ref(), |s| {
        (!s.associated).then(|| format!("{} is not in any AF array", subject(s)))
    })
);

#[cfg(test)]
mod tests {
    use super::is_mime_type;

    #[test]
    fn mime_types() {
        for good in [
            "text/plain",
            "application/vnd.ms-excel",
            "image/svg+xml",
            "a_b/c.d",
        ] {
            assert!(is_mime_type(good.as_bytes()), "{good}");
        }
        for bad in [
            "",
            "text",
            "text/",
            "/plain",
            "text/plain/x",
            "text plain/x",
            "té/x",
        ] {
            assert!(!is_mime_type(bad.as_bytes()), "{bad}");
        }
    }
}
