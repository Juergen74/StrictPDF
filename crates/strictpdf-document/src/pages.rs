//! The page tree (ISO 32000-1 §7.7.3).
//!
//! Traversal is iterative and bounded, follows `/Kids` only on Pages nodes,
//! and never visits a node twice. Structural problems are recorded as data
//! and traversal goes on wherever the page list stays well defined: a wrong
//! `/Count` or `/Parent` is a problem, not a dead end. Where a subtree
//! cannot be enumerated (a node of unknown type, `/Kids` that is not an
//! array, a cycle), the problem is recorded and the tree is incomplete.

use std::collections::HashSet;
use std::sync::Arc;

use strictpdf_core::{
    BudgetKind, ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget,
};
use strictpdf_parser::{Dictionary, Lookup, Value, ValueKind};

use crate::{CatalogError, Deref, Document, Field, NullCause, ResolvedObject};

/// Structural limits of a page-tree walk. Work is charged to the budget as
/// well; these caps keep memory bounded on hostile trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PageTreeLimits {
    pub nodes: usize,
    pub depth: usize,
}

impl Default for PageTreeLimits {
    fn default() -> Self {
        Self {
            nodes: 1_000_000,
            depth: 256,
        }
    }
}

/// A node of the page tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageNode {
    pub object: Arc<ResolvedObject>,
    /// Index of the parent node in [`PageTree::nodes`]; `None` for the root.
    pub parent: Option<usize>,
    pub kind: NodeKind,
}

impl PageNode {
    pub fn reference(&self) -> ObjRef {
        self.object.origin.id
    }

    pub fn dictionary(&self) -> &Dictionary {
        static EMPTY: Dictionary = Dictionary {
            entries: Vec::new(),
        };
        self.object.body.as_dictionary().unwrap_or(&EMPTY)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeKind {
    /// An intermediate node; `pages` is how many pages were found below it.
    Pages { pages: usize },
    /// A leaf.
    Page,
}

/// A structural problem found during the walk. Spans are in the
/// coordinates of the node's object (see `ObjectOrigin::provenance_of`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageTreeProblem {
    /// The Catalog's `/Pages` is a direct value, not a reference.
    PagesNotIndirect,
    /// The object is a stream or not a dictionary.
    NotADictionary {
        node: ObjRef,
    },
    /// `/Type` is missing or not `/Pages` or `/Page`; the subtree is skipped.
    UnknownType {
        node: ObjRef,
    },
    /// The root is a Page, not a Pages node.
    RootIsPage {
        node: ObjRef,
    },
    RootHasParent {
        node: ObjRef,
    },
    MissingParent {
        node: ObjRef,
    },
    /// `/Parent` does not refer to the node that lists this one in `/Kids`.
    WrongParent {
        node: ObjRef,
        declared: Option<ObjRef>,
    },
    /// `/Kids` is missing or not an array; the subtree is skipped.
    BadKids {
        node: ObjRef,
    },
    /// A `/Kids` element that is not an indirect reference.
    KidNotReference {
        node: ObjRef,
        at: ByteSpan,
    },
    /// A `/Kids` element that refers to nothing.
    DanglingKid {
        node: ObjRef,
        cause: NullCause,
    },
    /// A node reached a second time (shared child or cycle); not followed.
    Revisited {
        node: ObjRef,
        via: ObjRef,
    },
    /// `/Count` is missing, not a non-negative integer, or differs from the
    /// number of pages found below the node (`found`).
    WrongCount {
        node: ObjRef,
        declared: Option<i64>,
        found: usize,
    },
}

/// The page tree of the selected revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTree {
    /// Every node visited, root first, in traversal order.
    pub nodes: Vec<PageNode>,
    /// Pages in document order, as indexes into `nodes`.
    pub pages: Vec<usize>,
    pub problems: Vec<PageTreeProblem>,
    /// Incomplete when part of the tree could not be enumerated; `pages`
    /// then holds the pages that were found.
    pub completeness: Completeness,
}

impl PageTree {
    pub fn page(&self, index: usize) -> Option<&PageNode> {
        self.pages.get(index).and_then(|n| self.nodes.get(*n))
    }

    /// The node and its ancestors, nearest first.
    pub fn lineage(&self, node: usize) -> impl Iterator<Item = &PageNode> {
        let mut next = self.nodes.get(node).map(|_| node);
        std::iter::from_fn(move || {
            let current = self.nodes.get(next?)?;
            next = current.parent;
            Some(current)
        })
    }
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

struct Walk {
    tree: PageTree,
    seen: HashSet<ObjRef>,
    /// How many times part of the tree could not be enumerated.
    gaps: usize,
}

impl Walk {
    fn problem(&mut self, problem: PageTreeProblem) {
        self.tree.problems.push(problem);
    }

    fn incomplete(&mut self, reason: IncompleteReason) {
        self.gaps += 1;
        if self.tree.completeness.is_complete() {
            self.tree.completeness = Completeness::Incomplete(reason);
        }
    }

    fn malformed(&mut self, object: &ResolvedObject, detail: &'static str) {
        self.incomplete(IncompleteReason::Malformed {
            at: object.origin.provenance(),
            detail,
        });
    }
}

/// A frame of the explicit traversal stack.
struct Frame {
    node: usize,
    /// The `/Kids` elements, cloned once per node (no rescanning).
    kids: Vec<Value>,
    next: usize,
    first_page: usize,
    /// `Walk::gaps` when the frame was opened.
    gaps: usize,
}

impl Document<'_> {
    /// Walks the page tree from the Catalog's `/Pages`.
    pub fn page_tree(&self, limits: PageTreeLimits, budget: &mut WorkBudget) -> PageTree {
        let mut walk = Walk {
            tree: PageTree {
                nodes: Vec::new(),
                pages: Vec::new(),
                problems: Vec::new(),
                completeness: Completeness::Complete,
            },
            seen: HashSet::new(),
            gaps: 0,
        };
        // A fixed charge, so that even an empty tree is not free.
        if let Err(e) = budget.charge(BudgetKind::Work, 1) {
            walk.incomplete(IncompleteReason::BudgetExhausted { resource: e.kind });
            return walk.tree;
        }
        let catalog = match self.catalog(budget) {
            Ok(catalog) => catalog,
            Err(CatalogError::Incomplete(reason)) => {
                walk.incomplete(reason);
                return walk.tree;
            }
            Err(_) => {
                walk.incomplete(IncompleteReason::Malformed {
                    at: Provenance::default(),
                    detail: "document has no usable Catalog",
                });
                return walk.tree;
            }
        };
        let root = match self.field(catalog.dictionary(), b"Pages", budget) {
            Field::Present(entry, Deref::Value(value)) => match value.object() {
                Some(object) if entry.value.as_reference().is_some() => Arc::clone(object),
                _ => {
                    walk.problem(PageTreeProblem::PagesNotIndirect);
                    walk.malformed(
                        &catalog.object,
                        "Catalog Pages is not an indirect reference",
                    );
                    return walk.tree;
                }
            },
            Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                walk.incomplete(reason);
                return walk.tree;
            }
            _ => {
                walk.malformed(&catalog.object, "Catalog has no Pages");
                return walk.tree;
            }
        };
        self.walk(root, limits, budget, &mut walk);
        walk.tree
    }

    fn walk(
        &self,
        root: Arc<ResolvedObject>,
        limits: PageTreeLimits,
        budget: &mut WorkBudget,
        walk: &mut Walk,
    ) {
        let Some(root) = self.visit(root, None, budget, walk) else {
            return;
        };
        if walk.tree.nodes.get(root).map(|n| n.kind) == Some(NodeKind::Page) {
            let node = walk.tree.nodes[root].reference();
            walk.problem(PageTreeProblem::RootIsPage { node });
            walk.tree.pages.push(root);
            return;
        }
        let mut stack = vec![self.frame(root, budget, walk)];
        while let Some(frame) = stack.last_mut() {
            let parent = frame.node;
            let Some(kid) = frame.kids.get(frame.next).cloned() else {
                let found = walk.tree.pages.len() - frame.first_page;
                let uncertain = walk.gaps != frame.gaps;
                stack.pop();
                self.check_count(parent, found, uncertain, budget, walk);
                continue;
            };
            frame.next += 1;
            let parent_ref = walk.tree.nodes[parent].reference();
            if let Err(e) = budget.charge(BudgetKind::Work, 1) {
                walk.incomplete(IncompleteReason::BudgetExhausted { resource: e.kind });
                return;
            }
            let Some(reference) = kid.as_reference() else {
                walk.problem(PageTreeProblem::KidNotReference {
                    node: parent_ref,
                    at: kid.span,
                });
                let object = Arc::clone(&walk.tree.nodes[parent].object);
                walk.malformed(&object, "Kids element is not an indirect reference");
                continue;
            };
            if walk.seen.contains(&reference) {
                walk.problem(PageTreeProblem::Revisited {
                    node: reference,
                    via: parent_ref,
                });
                let object = Arc::clone(&walk.tree.nodes[parent].object);
                walk.malformed(&object, "page-tree node reached twice");
                continue;
            }
            let object = match self.deref(&kid, budget) {
                Deref::Value(value) => match value.object() {
                    Some(object) => Arc::clone(object),
                    None => continue,
                },
                Deref::Null(cause) => {
                    walk.problem(PageTreeProblem::DanglingKid {
                        node: parent_ref,
                        cause,
                    });
                    continue;
                }
                Deref::Incomplete(reason) => {
                    walk.incomplete(reason);
                    continue;
                }
            };
            if walk.tree.nodes.len() >= limits.nodes || stack.len() >= limits.depth {
                walk.incomplete(IncompleteReason::Unsupported {
                    feature: "page tree beyond the node or depth limit",
                });
                return;
            }
            let Some(child) = self.visit(object, Some(parent), budget, walk) else {
                continue;
            };
            match walk.tree.nodes[child].kind {
                NodeKind::Page => walk.tree.pages.push(child),
                NodeKind::Pages { .. } => {
                    let frame = self.frame(child, budget, walk);
                    stack.push(frame);
                }
            }
        }
    }

    /// Records a node and checks its own entries. `None` when the node
    /// cannot be part of the tree.
    fn visit(
        &self,
        object: Arc<ResolvedObject>,
        parent: Option<usize>,
        budget: &mut WorkBudget,
        walk: &mut Walk,
    ) -> Option<usize> {
        let node = object.origin.id;
        walk.seen.insert(node);
        let Some(dictionary) = object
            .body
            .as_dictionary()
            .filter(|_| object.stream.is_none())
        else {
            walk.problem(PageTreeProblem::NotADictionary { node });
            walk.malformed(&object, "page-tree node is not a dictionary");
            return None;
        };
        let kind = match self.field(dictionary, b"Type", budget) {
            Field::Present(_, Deref::Value(value)) => match value.value().as_name() {
                Some(b"Pages") => Some(NodeKind::Pages { pages: 0 }),
                Some(b"Page") => Some(NodeKind::Page),
                _ => None,
            },
            Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                walk.incomplete(reason);
                return None;
            }
            _ => None,
        };
        let Some(kind) = kind else {
            walk.problem(PageTreeProblem::UnknownType { node });
            walk.malformed(&object, "page-tree node has no Pages or Page type");
            return None;
        };
        let expected = parent.map(|p| walk.tree.nodes[p].reference());
        // Compared as a reference, never resolved: resolving `/Parent` would
        // re-read the parent (and its whole `/Kids`) once per child.
        if let Err(e) = budget.charge(BudgetKind::Work, len_u64(dictionary.len())) {
            walk.incomplete(IncompleteReason::BudgetExhausted { resource: e.kind });
        }
        let declared = match dictionary.get(b"Parent") {
            Lookup::Missing => None,
            Lookup::Unique(entry) if matches!(entry.value.kind, ValueKind::Null) => None,
            Lookup::Unique(entry) => Some(entry.value.as_reference()),
            Lookup::Duplicate(..) => Some(None),
        };
        match (expected, declared) {
            (None, None) => {}
            (None, Some(_)) => walk.problem(PageTreeProblem::RootHasParent { node }),
            (Some(_), None) => walk.problem(PageTreeProblem::MissingParent { node }),
            (Some(expected), Some(declared)) if declared != Some(expected) => {
                walk.problem(PageTreeProblem::WrongParent { node, declared });
            }
            (Some(_), Some(_)) => {}
        }
        walk.tree.nodes.push(PageNode {
            object,
            parent,
            kind,
        });
        Some(walk.tree.nodes.len() - 1)
    }

    fn frame(&self, node: usize, budget: &mut WorkBudget, walk: &mut Walk) -> Frame {
        let first_page = walk.tree.pages.len();
        let gaps = walk.gaps;
        let object = Arc::clone(&walk.tree.nodes[node].object);
        let reference = object.origin.id;
        let kids = match object
            .body
            .as_dictionary()
            .map(|d| self.field(d, b"Kids", budget))
        {
            Some(Field::Present(_, Deref::Value(value))) => match value.value().as_array() {
                Some(kids) => kids.to_vec(),
                None => {
                    walk.problem(PageTreeProblem::BadKids { node: reference });
                    walk.malformed(&object, "Pages Kids is not an array");
                    Vec::new()
                }
            },
            Some(Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason)) => {
                walk.incomplete(reason);
                Vec::new()
            }
            _ => {
                walk.problem(PageTreeProblem::BadKids { node: reference });
                walk.malformed(&object, "Pages Kids is missing");
                Vec::new()
            }
        };
        Frame {
            node,
            kids,
            next: 0,
            first_page,
            gaps,
        }
    }

    fn check_count(
        &self,
        node: usize,
        found: usize,
        uncertain: bool,
        budget: &mut WorkBudget,
        walk: &mut Walk,
    ) {
        let object = Arc::clone(&walk.tree.nodes[node].object);
        if let NodeKind::Pages { pages } = &mut walk.tree.nodes[node].kind {
            *pages = found;
        }
        let Some(dictionary) = object.body.as_dictionary() else {
            return;
        };
        let declared = match self.field(dictionary, b"Count", budget) {
            Field::Present(_, Deref::Value(value)) => match &value.value().kind {
                ValueKind::Integer(number) => Some(number.as_i64()),
                _ => Some(None),
            },
            Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                walk.incomplete(reason);
                return;
            }
            _ => Some(None),
        };
        // An integer beyond i64 cannot equal a page count that fits in
        // memory; the sign of a huge negative one is not even needed.
        let matches =
            matches!(declared, Some(Some(count)) if usize::try_from(count).ok() == Some(found));
        // Pages below this node that could not be enumerated make a
        // mismatch unproven.
        if !matches && !uncertain {
            walk.problem(PageTreeProblem::WrongCount {
                node: object.origin.id,
                declared: declared.flatten(),
                found,
            });
        }
    }
}
