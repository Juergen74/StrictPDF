//! Resource dictionary, effective version and extensions tests. Behaviours
//! ported from the 0.8 reference's `resource_model_tests`,
//! `resource_entries` tests, `effective_version` and `extensions` tests.
//! Changes of policy: indirect discriminators, ProcSet elements and
//! `/Version` values are followed instead of being reported unsupported.

use strictpdf_core::{Limits, WorkBudget};
use strictpdf_parser::{Inventory, StructureLimits, build_inventory};
use test_pdf::{E, Pdf, zero};

use crate::{
    AttributeLookup, CatalogVersion, CategoryEntries, CategoryLookup, Discriminator, Document,
    EntryProblem, ExtensionField, Extensions, ExtensionsProblem, Inheritable, NullCause,
    ObjectKind, OpenOptions, PageTreeLimits, PdfVersion, ResourceCategory, ResourcesError,
    RevisionPolicy,
};

/// Objects 1.. in order; object 1 is the Catalog. A body starting with
/// `stream:` is a stream object with that dictionary and empty data.
fn objects(header: &str, bodies: &[&str]) -> Pdf {
    let mut pdf = Pdf {
        bytes: header.as_bytes().to_vec(),
    };
    let mut entries = vec![zero()];
    for (i, body) in bodies.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 1;
        let at = match body.strip_prefix("stream:") {
            Some(dict) => {
                let inner = dict.trim().trim_start_matches("<<").trim_end_matches(">>");
                pdf.stream_obj(number, inner, b"")
            }
            None => pdf.obj(number, body),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf
}

const H17: &str = "%PDF-1.7\n";
const CATALOG: &str = "<< /Type /Catalog /Pages 2 0 R >>";
const PAGES: &str = "<< /Type /Pages /Kids [3 0 R] /Count 1 >>";

fn inventory(pdf: &Pdf) -> Inventory {
    build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap()
}

fn open<'a>(pdf: &'a Pdf, inventory: &'a Inventory) -> Document<'a> {
    Document::open(
        &pdf.bytes,
        inventory,
        RevisionPolicy::Latest,
        OpenOptions::default(),
    )
    .unwrap()
}

/// What the page's resources say, per category: `None` when absent, else
/// the problems of each named entry (or a container label).
#[derive(Debug, PartialEq)]
enum Seen {
    Absent,
    Null,
    Duplicate,
    Wrong(ObjectKind),
    Entries(Vec<(String, Option<EntryProblem>)>),
    ProcSet(Vec<bool>),
    Incomplete,
}

fn page_resources(pdf: &Pdf, category: ResourceCategory) -> Seen {
    page_resources_with(pdf, category, &mut WorkBudget::unlimited())
}

fn page_resources_with(pdf: &Pdf, category: ResourceCategory, budget: &mut WorkBudget) -> Seen {
    let inv = inventory(pdf);
    let doc = open(pdf, &inv);
    let tree = doc.page_tree(PageTreeLimits::default(), &mut WorkBudget::unlimited());
    let AttributeLookup::Found(attribute) = doc.page_attribute(
        &tree,
        0,
        Inheritable::Resources,
        &mut WorkBudget::unlimited(),
    ) else {
        panic!("no resources");
    };
    let resources = doc.resources(&attribute.value, attribute.origin).unwrap();
    match doc.resource_category(&resources, category, budget) {
        CategoryLookup::Absent => Seen::Absent,
        CategoryLookup::Null(_) => Seen::Null,
        CategoryLookup::Duplicate => Seen::Duplicate,
        CategoryLookup::Incomplete(_) => Seen::Incomplete,
        CategoryLookup::Present(value) => match doc.resource_entries(&value, budget) {
            CategoryEntries::Named(entries) => Seen::Entries(
                entries
                    .iter()
                    .map(|e| (String::from_utf8_lossy(e.name()).into_owned(), e.problem()))
                    .collect(),
            ),
            CategoryEntries::ProcSet(items) => {
                Seen::ProcSet(items.iter().map(|i| i.known).collect())
            }
            CategoryEntries::WrongContainer { found, .. } => Seen::Wrong(found),
            CategoryEntries::Incomplete(_) => Seen::Incomplete,
        },
    }
}

fn page(resources: &str) -> String {
    format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources {resources} >>")
}

fn ok(names: &[&str]) -> Seen {
    Seen::Entries(names.iter().map(|n| ((*n).to_owned(), None)).collect())
}

#[test]
fn categories_are_read_directly_and_through_references() {
    let p = page("<< /Font << /F1 5 0 R >> /XObject 4 0 R >>");
    let pdf = objects(
        H17,
        &[
            CATALOG,
            PAGES,
            &p,
            "<< /Im1 6 0 R >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "stream:<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] >>",
        ],
    );
    assert_eq!(page_resources(&pdf, ResourceCategory::Font), ok(&["F1"]));
    assert_eq!(
        page_resources(&pdf, ResourceCategory::XObject),
        ok(&["Im1"])
    );
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Shading),
        Seen::Absent
    );
}

#[test]
fn inherited_resources_come_from_the_ancestor() {
    let pdf = objects(
        H17,
        &[
            CATALOG,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources << /ExtGState << /G0 << /LW 1 >> >> >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>",
        ],
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let tree = doc.page_tree(PageTreeLimits::default(), &mut WorkBudget::unlimited());
    let AttributeLookup::Found(attribute) = doc.page_attribute(
        &tree,
        0,
        Inheritable::Resources,
        &mut WorkBudget::unlimited(),
    ) else {
        panic!("no resources");
    };
    assert!(attribute.inherited);
    assert_eq!(attribute.origin.id.num, 2);
    let resources = doc.resources(&attribute.value, attribute.origin).unwrap();
    assert_eq!(resources.origin.id.num, 2);
    let CategoryLookup::Present(value) = doc.resource_category(
        &resources,
        ResourceCategory::ExtGState,
        &mut WorkBudget::unlimited(),
    ) else {
        panic!("no ExtGState");
    };
    let CategoryEntries::Named(entries) =
        doc.resource_entries(&value, &mut WorkBudget::unlimited())
    else {
        panic!("not named");
    };
    assert_eq!(entries[0].provenance.object.map(|o| o.num), Some(2));
}

#[test]
fn wrong_entry_types_are_reported_and_null_is_allowed() {
    let p = page(
        "<< /XObject << /A 4 0 R /B << /Subtype /Form >> /C null /D 9 0 R >> \
           /ColorSpace << /CS0 /DeviceRGB /CS1 [/ICCBased 4 0 R] /CS2 << >> >> >>",
    );
    let pdf = objects(H17, &[CATALOG, PAGES, &p, "stream:<< /Subtype /Image >>"]);
    assert_eq!(
        page_resources(&pdf, ResourceCategory::XObject),
        Seen::Entries(vec![
            ("A".into(), None),
            (
                "B".into(),
                Some(EntryProblem::WrongType(ObjectKind::Dictionary))
            ),
            ("C".into(), None),
            // Object 9 does not exist: null, so allowed.
            ("D".into(), None),
        ])
    );
    assert_eq!(
        page_resources(&pdf, ResourceCategory::ColorSpace),
        Seen::Entries(vec![
            ("CS0".into(), None),
            ("CS1".into(), None),
            (
                "CS2".into(),
                Some(EntryProblem::WrongType(ObjectKind::Dictionary))
            ),
        ])
    );
}

#[test]
fn wrong_category_containers_are_reported() {
    let p = page("<< /Font [1 2] /ProcSet << >> /Pattern 4 0 R >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p, "stream:<< >>"]);
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Font),
        Seen::Wrong(ObjectKind::Array)
    );
    assert_eq!(
        page_resources(&pdf, ResourceCategory::ProcSet),
        Seen::Wrong(ObjectKind::Dictionary)
    );
    // A stream is not a category dictionary even though its dictionary is.
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Pattern),
        Seen::Wrong(ObjectKind::Stream)
    );
}

#[test]
fn null_and_duplicate_categories() {
    let p = page("<< /Font null /Font << >> /XObject 9 0 R /Shading null >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p]);
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Font),
        Seen::Duplicate
    );
    assert_eq!(page_resources(&pdf, ResourceCategory::XObject), Seen::Null);
    assert_eq!(page_resources(&pdf, ResourceCategory::Shading), Seen::Null);
}

#[test]
fn duplicate_resource_names_are_flagged() {
    let p = page("<< /ExtGState << /G0 << >> /G1 << >> /G0 << >> >> >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p]);
    assert_eq!(
        page_resources(&pdf, ResourceCategory::ExtGState),
        Seen::Entries(vec![
            ("G0".into(), Some(EntryProblem::DuplicateName)),
            ("G1".into(), None),
            ("G0".into(), Some(EntryProblem::DuplicateName)),
        ])
    );
}

#[test]
fn pattern_and_shading_discriminators_match_the_container() {
    let p = page(
        "<< /Pattern << /Tiling 4 0 R /Axial << /PatternType 2 /Shading 6 0 R >> \
                        /BadTiling << /PatternType 1 >> /BadShadingPattern 5 0 R >> \
           /Shading << /Sh1 << /ShadingType 2 >> /Sh4 7 0 R /Sh5 << /ShadingType 5 >> \
                       /Sh8 << /ShadingType 8 >> /ShNone << /ColorSpace /DeviceRGB >> \
                       /ShReal << /ShadingType 2.0 >> /ShIndirect << /ShadingType 8 0 R >> >> >>",
    );
    let pdf = objects(
        H17,
        &[
            CATALOG,
            PAGES,
            &p,
            "stream:<< /PatternType 1 /PaintType 1 >>",
            "stream:<< /PatternType 2 >>",
            "<< /ShadingType 2 >>",
            "stream:<< /ShadingType 4 >>",
            "3",
        ],
    );
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Pattern),
        Seen::Entries(vec![
            ("Tiling".into(), None),
            ("Axial".into(), None),
            (
                "BadTiling".into(),
                Some(EntryProblem::StreamMismatch {
                    subtype: 1,
                    is_stream: false
                })
            ),
            (
                "BadShadingPattern".into(),
                Some(EntryProblem::StreamMismatch {
                    subtype: 2,
                    is_stream: true
                })
            ),
        ])
    );
    assert_eq!(
        page_resources(&pdf, ResourceCategory::Shading),
        Seen::Entries(vec![
            ("Sh1".into(), None),
            ("Sh4".into(), None),
            (
                "Sh5".into(),
                Some(EntryProblem::StreamMismatch {
                    subtype: 5,
                    is_stream: false
                })
            ),
            (
                "Sh8".into(),
                Some(EntryProblem::Discriminator(Discriminator::OutOfRange(8)))
            ),
            (
                "ShNone".into(),
                Some(EntryProblem::Discriminator(Discriminator::Absent))
            ),
            (
                "ShReal".into(),
                Some(EntryProblem::Discriminator(Discriminator::NotAnInteger))
            ),
            // An indirect ShadingType is followed (0.8 gave up here).
            ("ShIndirect".into(), None),
        ])
    );
}

#[test]
fn procset_elements_are_classified() {
    let p = page("<< /ProcSet [/PDF /Text 4 0 R /Bogus 7] >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p, "/ImageC"]);
    assert_eq!(
        page_resources(&pdf, ResourceCategory::ProcSet),
        Seen::ProcSet(vec![true, true, true, false, false])
    );
}

#[test]
fn resources_that_are_not_a_dictionary_are_an_error() {
    let p = page("4 0 R");
    let pdf = objects(H17, &[CATALOG, PAGES, &p, "stream:<< >>"]);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let tree = doc.page_tree(PageTreeLimits::default(), &mut WorkBudget::unlimited());
    let AttributeLookup::Found(attribute) = doc.page_attribute(
        &tree,
        0,
        Inheritable::Resources,
        &mut WorkBudget::unlimited(),
    ) else {
        panic!("no resources");
    };
    let Err(ResourcesError::NotADictionary { found, provenance }) =
        doc.resources(&attribute.value, attribute.origin)
    else {
        panic!("accepted a stream");
    };
    assert_eq!(found, Some(ObjectKind::Stream));
    assert_eq!(provenance.object.map(|o| o.num), Some(4));
}

#[test]
fn unknown_resource_keys_are_listed() {
    let p = page("<< /Font << >> /Foo 1 /Bar << >> >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p]);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let tree = doc.page_tree(PageTreeLimits::default(), &mut WorkBudget::unlimited());
    let AttributeLookup::Found(attribute) = doc.page_attribute(
        &tree,
        0,
        Inheritable::Resources,
        &mut WorkBudget::unlimited(),
    ) else {
        panic!("no resources");
    };
    let resources = doc.resources(&attribute.value, attribute.origin).unwrap();
    let unknown: Vec<_> = resources.unknown_keys().map(|e| e.key.clone()).collect();
    assert_eq!(unknown, vec![b"Foo".to_vec(), b"Bar".to_vec()]);
}

#[test]
fn entry_reading_stops_when_the_budget_runs_out() {
    let p = page("<< /Font << /F1 << >> /F2 << >> /F3 << >> >> >>");
    let pdf = objects(H17, &[CATALOG, PAGES, &p]);
    let mut budget = WorkBudget::new(Limits::unlimited().with_work(3));
    assert_eq!(
        page_resources_with(&pdf, ResourceCategory::Font, &mut budget),
        Seen::Incomplete
    );
}

fn version_of(header: &str, catalog: &str) -> crate::EffectiveVersion {
    let pdf = objects(
        header,
        &[catalog, "<< /Type /Pages /Kids [] /Count 0 >>", "/1.7"],
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let catalog = doc.catalog(&mut budget).unwrap();
    doc.version(&catalog, &mut budget)
}

#[test]
fn effective_version_takes_the_later_of_header_and_catalog() {
    let v = version_of(
        "%PDF-1.4\n",
        "<< /Type /Catalog /Pages 2 0 R /Version /1.7 >>",
    );
    assert!(
        matches!(v.catalog, CatalogVersion::Declared { version, .. } if version == PdfVersion::new(1, 7))
    );
    assert_eq!(v.effective(), Some(PdfVersion::new(1, 7)));
    assert!(!v.catalog_is_older());

    let v = version_of(H17, "<< /Type /Catalog /Pages 2 0 R /Version /1.4 >>");
    assert_eq!(v.effective(), Some(PdfVersion::new(1, 7)));
    assert!(v.catalog_is_older());

    let v = version_of(H17, CATALOG);
    assert_eq!(v.catalog, CatalogVersion::Absent);
    assert_eq!(v.effective(), Some(PdfVersion::new(1, 7)));

    let v = version_of(H17, "<< /Type /Catalog /Pages 2 0 R /Version null >>");
    assert_eq!(v.catalog, CatalogVersion::Null(NullCause::Explicit));
    assert_eq!(v.effective(), Some(PdfVersion::new(1, 7)));
}

#[test]
fn indirect_and_malformed_catalog_versions() {
    let v = version_of(
        "%PDF-1.4\n",
        "<< /Type /Catalog /Pages 2 0 R /Version 3 0 R >>",
    );
    assert_eq!(v.effective(), Some(PdfVersion::new(1, 7)));

    let v = version_of(H17, "<< /Type /Catalog /Pages 2 0 R /Version /seven >>");
    assert!(matches!(v.catalog, CatalogVersion::Unrecognized { ref name, .. } if name == b"seven"));
    assert_eq!(v.effective(), None);

    let v = version_of(H17, "<< /Type /Catalog /Pages 2 0 R /Version (1.7) >>");
    assert!(matches!(v.catalog, CatalogVersion::NotAName { .. }));

    let v = version_of(
        H17,
        "<< /Type /Catalog /Pages 2 0 R /Version /1.7 /Version /1.6 >>",
    );
    assert_eq!(v.catalog, CatalogVersion::Duplicate);
}

#[test]
fn version_names_parse_strictly() {
    assert_eq!(PdfVersion::parse_name(b"1.7"), Some(PdfVersion::new(1, 7)));
    assert_eq!(PdfVersion::parse_name(b"2.0"), Some(PdfVersion::new(2, 0)));
    assert_eq!(
        PdfVersion::parse_name(b"01.07"),
        Some(PdfVersion::new(1, 7))
    );
    for bad in [
        &b"1"[..],
        b"1.",
        b".7",
        b"1.7.1",
        b"+1.7",
        b"1.x",
        b"300.1",
        b"",
    ] {
        assert_eq!(PdfVersion::parse_name(bad), None, "{bad:?}");
    }
}

fn extensions_of(catalog_extra: &str, more: &[&str]) -> Extensions {
    let catalog = format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>");
    let mut bodies = vec![catalog.as_str(), "<< /Type /Pages /Kids [] /Count 0 >>"];
    bodies.extend_from_slice(more);
    let pdf = objects(H17, &bodies);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let catalog = doc.catalog(&mut budget).unwrap();
    doc.extensions(&catalog, &mut budget)
}

#[test]
fn developer_extensions_are_read() {
    let Extensions::Present {
        declarations,
        problems,
    } = extensions_of(
        "/Extensions << /Type /Extensions /ADBE << /Type /DeveloperExtensions /BaseVersion /1.7 /ExtensionLevel 3 >> /XYZ 3 0 R >>",
        &[
            "[<< /BaseVersion /1.7 /ExtensionLevel 1 /URL (u) >> << /BaseVersion /1.7 /ExtensionLevel 2 >>]",
        ],
    )
    else {
        panic!("no extensions");
    };
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(declarations.len(), 3);
    let adbe = &declarations[0];
    assert_eq!(adbe.prefix, b"ADBE");
    assert_eq!(
        adbe.kind,
        ExtensionField::Value(b"DeveloperExtensions".to_vec())
    );
    assert_eq!(
        adbe.base_version,
        ExtensionField::Value(PdfVersion::new(1, 7))
    );
    assert_eq!(adbe.level, ExtensionField::Value(3));
    assert_eq!(declarations[1].prefix, b"XYZ");
    assert_eq!(declarations[1].kind, ExtensionField::Absent);
    assert_eq!(declarations[1].other_keys, vec![b"URL".to_vec()]);
    assert_eq!(declarations[2].level, ExtensionField::Value(2));
}

#[test]
fn malformed_developer_extensions_are_reported() {
    let Extensions::Present {
        declarations,
        problems,
    } = extensions_of(
        "/Extensions << /Type /Other /ADBE << /BaseVersion (1.7) /ExtensionLevel 3.5 >> /Bad 4 /Null null >>",
        &[],
    )
    else {
        panic!("no extensions");
    };
    assert_eq!(declarations.len(), 1);
    assert!(matches!(
        declarations[0].base_version,
        ExtensionField::Malformed(_)
    ));
    assert!(matches!(
        declarations[0].level,
        ExtensionField::Malformed(_)
    ));
    assert!(matches!(problems[0], ExtensionsProblem::WrongType { .. }));
    assert!(
        matches!(&problems[1], ExtensionsProblem::NotAnExtension { prefix, .. } if prefix == b"Bad")
    );
    assert_eq!(problems.len(), 2);

    let Extensions::Present { problems, .. } =
        extensions_of("/Extensions << /A << /BaseVersion /1.7 >> /A << >> >>", &[])
    else {
        panic!("no extensions");
    };
    assert!(
        matches!(&problems[0], ExtensionsProblem::DuplicatePrefix { prefix } if prefix == b"A")
    );

    let Extensions::Present { problems, .. } = extensions_of("/Extensions [1]", &[]) else {
        panic!("no extensions");
    };
    assert!(matches!(
        problems[0],
        ExtensionsProblem::NotADictionary { .. }
    ));

    assert_eq!(extensions_of("", &[]), Extensions::Absent);
}
