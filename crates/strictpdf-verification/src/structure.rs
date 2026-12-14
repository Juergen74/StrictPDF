//! The logical structure tree (ISO 32000-1 §14.7.2): the names of its
//! structure types, as veraPDF reaches them. The walk starts at the
//! Catalog's `/StructTreeRoot` and follows `/K`: a dictionary child is a
//! structure element when it has no `/Type` or `/Type /StructElem`
//! (marked-content and object references are not followed). The root's
//! `/RoleMap` contributes each key whose value is a name, and that value.

use std::collections::HashSet;

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CatalogError, Deref, Document, ObjectOrigin, ValueRef};
use strictpdf_parser::{Dictionary, Value};

use crate::lookup::{Gap, dictionary_of, origin_of, provenance, read};
use crate::{Facts, Observation};

/// Deepest nesting of structure elements followed.
const ELEMENT_DEPTH: usize = 256;

/// Where a structure type name stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StructureNameRole {
    /// `/S` of a structure element.
    ElementType,
    /// A key of the structure tree root's `/RoleMap`.
    RoleMapKey,
    /// A name value of the structure tree root's `/RoleMap`.
    RoleMapValue,
}

/// One structure type name, as its decoded bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureNameFact {
    pub role: StructureNameRole,
    pub name: Vec<u8>,
}

pub(crate) fn collect(
    document: &Document<'_>,
    budget: &mut WorkBudget,
) -> Facts<StructureNameFact> {
    let catalog = match document.catalog(budget) {
        Ok(catalog) => catalog,
        Err(CatalogError::Incomplete(reason)) => return Facts::unknown(reason),
        Err(_) => {
            return Facts::unknown(IncompleteReason::Malformed {
                at: Provenance::default(),
                detail: "document has no usable Catalog",
            });
        }
    };
    let origin = catalog.object.origin;
    let mut walker = Walker {
        document,
        gap: Gap::default(),
        seen: HashSet::new(),
        names: Vec::new(),
    };
    let Some(root) = read(
        document,
        catalog.dictionary(),
        b"StructTreeRoot",
        origin,
        &mut walker.gap,
        budget,
    ) else {
        return walker.gap.facts(walker.names);
    };
    let Some(root_dictionary) = dictionary_of(&root) else {
        return walker.gap.facts(walker.names);
    };
    let root_origin = origin_of(&root, origin);
    if let Some(object) = root.object() {
        walker.seen.insert(object.origin.id);
    }
    walker.role_map(root_dictionary, root_origin, budget);
    walker.children(root_dictionary, root_origin, 0, budget);
    walker.gap.facts(walker.names)
}

struct Walker<'d, 'a> {
    document: &'d Document<'a>,
    gap: Gap,
    seen: HashSet<ObjRef>,
    names: Vec<Observation<StructureNameFact>>,
}

impl Walker<'_, '_> {
    fn push(&mut self, role: StructureNameRole, name: &[u8], provenance: Provenance) {
        self.names.push(Observation {
            fact: StructureNameFact {
                role,
                name: name.to_vec(),
            },
            provenance,
        });
    }

    fn role_map(&mut self, root: &Dictionary, origin: ObjectOrigin, budget: &mut WorkBudget) {
        let Some(map) = read(
            self.document,
            root,
            b"RoleMap",
            origin,
            &mut self.gap,
            budget,
        ) else {
            return;
        };
        let Some(entries) = dictionary_of(&map) else {
            return;
        };
        let map_origin = origin_of(&map, origin);
        for entry in entries.iter() {
            let target = match self.document.deref(&entry.value, budget) {
                Deref::Value(value) => value,
                Deref::Incomplete(reason) => {
                    self.gap.note(reason);
                    continue;
                }
                _ => continue,
            };
            let Some(name) = target.value().as_name() else {
                continue;
            };
            let at = map_origin.provenance_of(entry.key_span);
            self.push(StructureNameRole::RoleMapKey, &entry.key, at);
            self.push(StructureNameRole::RoleMapValue, name, at);
        }
    }

    /// The structure elements among the `/K` children of `node`.
    fn children(
        &mut self,
        node: &Dictionary,
        origin: ObjectOrigin,
        depth: usize,
        budget: &mut WorkBudget,
    ) {
        let Some(kids) = read(self.document, node, b"K", origin, &mut self.gap, budget) else {
            return;
        };
        let kids_origin = origin_of(&kids, origin);
        if let Some(items) = kids.value().as_array() {
            for item in items {
                self.element(item, kids_origin, depth, budget);
            }
        } else {
            self.element_at(kids, origin, depth, budget);
        }
    }

    fn element(
        &mut self,
        value: &Value,
        container: ObjectOrigin,
        depth: usize,
        budget: &mut WorkBudget,
    ) {
        match self.document.deref(value, budget) {
            Deref::Value(element) => self.element_at(element, container, depth, budget),
            Deref::Incomplete(reason) => self.gap.note(reason),
            _ => {}
        }
    }

    /// A resolved child: followed when it is a structure element.
    fn element_at(
        &mut self,
        element: ValueRef<'_>,
        container: ObjectOrigin,
        depth: usize,
        budget: &mut WorkBudget,
    ) {
        let Some(dictionary) = dictionary_of(&element) else {
            return;
        };
        let origin = origin_of(&element, container);
        let kind = read(
            self.document,
            dictionary,
            b"Type",
            origin,
            &mut self.gap,
            budget,
        );
        // A `/Type` that is not a name counts as absent.
        if kind.is_some_and(|kind| {
            kind.value()
                .as_name()
                .is_some_and(|name| name != b"StructElem")
        }) {
            return;
        }
        if let Some(object) = element.object()
            && !self.seen.insert(object.origin.id)
        {
            return;
        }
        if depth >= ELEMENT_DEPTH {
            return self.gap.note(IncompleteReason::Malformed {
                at: origin.provenance(),
                detail: "structure tree too deep",
            });
        }
        if let Some(structure_type) = read(
            self.document,
            dictionary,
            b"S",
            origin,
            &mut self.gap,
            budget,
        ) && let Some(name) = structure_type.value().as_name()
        {
            let at = provenance(&structure_type, origin);
            self.push(StructureNameRole::ElementType, name, at);
        }
        self.children(dictionary, origin, depth + 1, budget);
    }
}
