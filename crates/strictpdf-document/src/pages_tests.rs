//! Page tree, inherited attribute and page box tests. Behaviours ported
//! from the 0.8 reference's `page_tree_tests`, `inherited_attributes_tests`
//! and `page_boxes_tests`, with one change of policy: structural problems
//! are recorded and the walk goes on where the page list stays defined.

use strictpdf_core::{Limits, ObjRef, WorkBudget};
use strictpdf_parser::{Inventory, StructureLimits, ValueKind, build_inventory};
use test_pdf::{E, Pdf, zero};

use crate::{
    AttributeLookup, BoxValue, Document, Inheritable, NodeKind, NullCause, OpenOptions, PageBox,
    PageTree, PageTreeLimits, PageTreeProblem, Rect, RevisionPolicy,
};

/// Objects 1.. in order; object 1 is the Catalog.
fn objects(bodies: &[&str]) -> Pdf {
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    for (i, body) in bodies.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 1;
        entries.push((number, E::Used(pdf.obj(number, body))));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf
}

const CATALOG: &str = "<< /Type /Catalog /Pages 2 0 R >>";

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

fn walk(pdf: &Pdf) -> PageTree {
    let inv = inventory(pdf);
    let doc = open(pdf, &inv);
    doc.page_tree(PageTreeLimits::default(), &mut WorkBudget::unlimited())
}

fn page_refs(tree: &PageTree) -> Vec<u32> {
    tree.pages
        .iter()
        .map(|n| tree.nodes[*n].reference().num)
        .collect()
}

#[test]
fn nested_tree_keeps_document_order_and_parents() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 3 >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 6 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 3 0 R >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Page /Parent 3 0 R >>",
    ]);
    let tree = walk(&pdf);
    assert!(tree.completeness.is_complete(), "{:?}", tree.completeness);
    assert!(tree.problems.is_empty(), "{:?}", tree.problems);
    assert_eq!(page_refs(&tree), [4, 6, 5]);
    assert_eq!(tree.nodes[0].kind, NodeKind::Pages { pages: 3 });
    let lineage: Vec<u32> = tree
        .lineage(tree.pages[0])
        .map(|n| n.reference().num)
        .collect();
    assert_eq!(lineage, [4, 3, 2]);
}

#[test]
fn empty_tree_is_complete_and_not_free() {
    let pdf = objects(&[CATALOG, "<< /Type /Pages /Kids [] /Count 0 >>"]);
    let tree = walk(&pdf);
    assert!(tree.completeness.is_complete());
    assert!(tree.pages.is_empty());
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut none = WorkBudget::new(Limits::unlimited().with_work(0));
    assert!(
        !doc.page_tree(PageTreeLimits::default(), &mut none)
            .completeness
            .is_complete()
    );
}

#[test]
fn wrong_counts_and_parents_are_problems_not_dead_ends() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 5 /Parent 1 0 R >>",
        "<< /Type /Page /Parent 1 0 R >>",
        "<< /Type /Page >>",
    ]);
    let tree = walk(&pdf);
    assert!(tree.completeness.is_complete());
    assert_eq!(page_refs(&tree), [3, 4]);
    let r = |n| ObjRef::new(n, 0);
    assert_eq!(
        tree.problems,
        [
            PageTreeProblem::RootHasParent { node: r(2) },
            PageTreeProblem::WrongParent {
                node: r(3),
                declared: Some(r(1))
            },
            PageTreeProblem::MissingParent { node: r(4) },
            PageTreeProblem::WrongCount {
                node: r(2),
                declared: Some(5),
                found: 2
            },
        ]
    );
}

#[test]
fn negative_and_huge_counts_never_match() {
    for count in [
        "-1",
        "-18446744073709551616",
        "18446744073709551616",
        "/Two",
        "-0",
    ] {
        let catalog_tree = format!("<< /Type /Pages /Kids [] /Count {count} >>");
        let pdf = objects(&[CATALOG, &catalog_tree]);
        let tree = walk(&pdf);
        let mismatch = tree
            .problems
            .iter()
            .any(|p| matches!(p, PageTreeProblem::WrongCount { .. }));
        // `-0` is zero (0.8 audit); everything else is wrong for no pages.
        assert_eq!(mismatch, count != "-0", "{count}");
    }
}

#[test]
fn cycles_and_shared_children_are_visited_once_and_make_the_tree_incomplete() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R >>",
    ]);
    let tree = walk(&pdf);
    assert_eq!(page_refs(&tree), [3]);
    assert!(matches!(
        tree.problems.as_slice(),
        [PageTreeProblem::Revisited { .. }]
    ));
    assert!(!tree.completeness.is_complete());

    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [2 0 R] /Count 1 >>",
    ]);
    let tree = walk(&pdf);
    assert!(tree.pages.is_empty());
    assert!(
        tree.problems
            .iter()
            .any(|p| matches!(p, PageTreeProblem::Revisited { node, .. } if node.num == 2))
    );
    // The descendant could not be enumerated, so Count mismatches are not
    // claimed.
    assert!(
        !tree
            .problems
            .iter()
            .any(|p| matches!(p, PageTreeProblem::WrongCount { .. }))
    );
}

#[test]
fn unknown_nodes_and_bad_kids_skip_only_their_subtree() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R 20 0 R] /Count 3 >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Thing /Parent 2 0 R >>",
        "<< /Type /Pages /Parent 2 0 R /Kids 5 /Count 1 >>",
        "[1 2]",
        "<< /Type /Page /Parent 2 0 R /Kids [3 0 R] >>",
    ]);
    let tree = walk(&pdf);
    assert_eq!(page_refs(&tree), [3, 7]);
    assert!(!tree.completeness.is_complete());
    let r = |n| ObjRef::new(n, 0);
    assert_eq!(
        tree.problems,
        [
            PageTreeProblem::UnknownType { node: r(4) },
            PageTreeProblem::BadKids { node: r(5) },
            PageTreeProblem::NotADictionary { node: r(6) },
            PageTreeProblem::DanglingKid {
                node: r(2),
                cause: NullCause::Missing { reference: r(20) }
            },
        ]
    );
}

#[test]
fn direct_pages_or_kids_are_not_followed() {
    let pdf = objects(&["<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> >>"]);
    let tree = walk(&pdf);
    assert_eq!(tree.problems, [PageTreeProblem::PagesNotIndirect]);
    assert!(!tree.completeness.is_complete());
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [<< /Type /Page >>] /Count 1 >>",
    ]);
    let tree = walk(&pdf);
    assert!(matches!(
        tree.problems.as_slice(),
        [PageTreeProblem::KidNotReference { .. }]
    ));
}

#[test]
fn depth_limit_is_incomplete() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 3 0 R >>",
    ]);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let limits = PageTreeLimits {
        depth: 2,
        ..PageTreeLimits::default()
    };
    let tree = doc.page_tree(limits, &mut budget);
    assert!(!tree.completeness.is_complete());
    let limits = PageTreeLimits {
        depth: 3,
        ..PageTreeLimits::default()
    };
    assert_eq!(doc.page_tree(limits, &mut budget).pages.len(), 1);
}

/// Three pages with inherited attributes (0.8
/// `multi_page_precedence_null_absence_and_provenance`).
fn inheritance() -> Pdf {
    objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 /Resources << /Font 9 0 R >> \
         /MediaBox [0 0 600 800] /Rotate 90 >>",
        "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 /CropBox [0 0 10 10] /Rotate 180 >>",
        "<< /Type /Page /Parent 3 0 R /Resources << >> /Rotate null >>",
        "<< /Type /Page /Parent 3 0 R /MediaBox null /Rotate 270 >>",
        "<< /Type /Page /Parent 2 0 R /Resources null /CropBox null >>",
    ])
}

#[test]
fn attributes_are_inherited_nearest_first_and_null_is_absent() {
    let pdf = inheritance();
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut b = WorkBudget::unlimited();
    let tree = doc.page_tree(PageTreeLimits::default(), &mut b);
    assert_eq!(page_refs(&tree), [4, 5, 6]);
    let mut holder = |page, attribute| match doc.page_attribute(&tree, page, attribute, &mut b) {
        AttributeLookup::Found(found) => Some((found.holder.num, found.inherited)),
        AttributeLookup::Absent => None,
        other => panic!("{other:?}"),
    };
    assert_eq!(holder(0, Inheritable::Resources), Some((4, false)));
    assert_eq!(holder(0, Inheritable::MediaBox), Some((2, true)));
    assert_eq!(holder(0, Inheritable::CropBox), Some((3, true)));
    // `/Rotate null` on the page: inherited from the parent.
    assert_eq!(holder(0, Inheritable::Rotate), Some((3, true)));
    assert_eq!(holder(1, Inheritable::Resources), Some((2, true)));
    assert_eq!(holder(1, Inheritable::MediaBox), Some((2, true)));
    assert_eq!(holder(1, Inheritable::Rotate), Some((5, false)));
    assert_eq!(holder(2, Inheritable::Resources), Some((2, true)));
    assert_eq!(holder(2, Inheritable::CropBox), None);
    let AttributeLookup::Found(found) =
        doc.page_attribute(&tree, 1, Inheritable::Resources, &mut b)
    else {
        panic!("resources not found");
    };
    assert!(matches!(found.value.value().kind, ValueKind::Dictionary(_)));
    assert!(pdf.bytes[found.provenance.span.unwrap().start..].starts_with(b"<< /Font 9 0 R >>"));
}

#[test]
fn page_boxes_default_clip_and_keep_the_declared_value() {
    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 600 800] >>",
        "<< /Type /Page /Parent 2 0 R /CropBox [700 900 -10 -10] /TrimBox [10 10 20 20] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1] >>",
        "<< /Type /Page /Parent 2 0 R /ArtBox [1000 1000 2000 2000] >>",
    ]);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut b = WorkBudget::unlimited();
    let tree = doc.page_tree(PageTreeLimits::default(), &mut b);
    let media = Rect::from_corners([0.0, 0.0, 600.0, 800.0]);

    let crop = doc.page_box(&tree, 0, PageBox::CropBox, &mut b);
    let BoxValue::Declared {
        declared,
        effective,
        holder,
        ..
    } = crop
    else {
        panic!("{crop:?}");
    };
    assert_eq!(declared, Rect::from_corners([-10.0, -10.0, 700.0, 900.0]));
    assert_eq!(effective, Some(media));
    assert_eq!(holder.num, 3);
    assert_eq!(
        doc.page_box(&tree, 0, PageBox::TrimBox, &mut b).effective(),
        Some(Rect::from_corners([10.0, 10.0, 20.0, 20.0]))
    );
    assert_eq!(
        doc.page_box(&tree, 0, PageBox::BleedBox, &mut b),
        BoxValue::Default {
            effective: Some(media)
        }
    );
    assert!(matches!(
        doc.page_box(&tree, 1, PageBox::MediaBox, &mut b),
        BoxValue::Malformed { .. }
    ));
    // Outside the MediaBox: declared kept, nothing effective.
    let art = doc.page_box(&tree, 2, PageBox::ArtBox, &mut b);
    assert!(
        matches!(
            art,
            BoxValue::Declared {
                effective: None,
                ..
            }
        ),
        "{art:?}"
    );

    let pdf = objects(&[
        CATALOG,
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R >>",
    ]);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let tree = doc.page_tree(PageTreeLimits::default(), &mut b);
    assert_eq!(
        doc.page_box(&tree, 0, PageBox::MediaBox, &mut b),
        BoxValue::Missing
    );
    assert_eq!(
        doc.page_box(&tree, 0, PageBox::CropBox, &mut b),
        BoxValue::Default { effective: None }
    );
}

#[test]
fn wide_trees_cost_linear_work() {
    // Resolving each kid's /Parent would re-read the root's 3,000-element
    // /Kids per page (0.8 audit: index /Kids once per node). 50 MB of work
    // would be spent that way; 2 MB is plenty when it is linear.
    let kids: Vec<String> = (3..3003).map(|n| format!("{n} 0 R")).collect();
    let root = format!("<< /Type /Pages /Kids [{}] /Count 3000 >>", kids.join(" "));
    let mut bodies = vec![CATALOG.to_string(), root];
    bodies.extend((0..3000).map(|_| "<< /Type /Page /Parent 2 0 R >>".to_string()));
    let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let pdf = objects(&bodies);
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::new(Limits::unlimited().with_work(2_000_000));
    let tree = doc.page_tree(PageTreeLimits::default(), &mut budget);
    assert!(tree.completeness.is_complete(), "{:?}", tree.completeness);
    assert_eq!(tree.pages.len(), 3000);
}
