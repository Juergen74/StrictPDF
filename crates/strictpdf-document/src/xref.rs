//! The effective cross-reference view of the selected revision (ISO 32000-1
//! §7.5.4, §7.5.6): for each object number, the newest entry in that
//! revision or an earlier one. Newer entries win by object number, whatever
//! their generation; a free entry hides older definitions.

use std::collections::BTreeMap;

use strictpdf_core::{BudgetKind, Completeness, IncompleteReason, ObjRef, RevisionId, WorkBudget};
use strictpdf_parser::{EntryKind, XrefEntry};

use crate::Document;
use crate::document::revision_id;

/// A cross-reference entry in effect, and the revision whose section holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveEntry {
    pub entry: XrefEntry,
    pub revision: RevisionId,
}

/// A free entry whose `next` pointer does not lead to another free entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FreeListProblem {
    /// The target object number is in use (directly or compressed).
    TargetInUse { free: EffectiveEntry, target: u64 },
    /// No revision up to the selected one has an entry for the target.
    TargetMissing { free: EffectiveEntry, target: u64 },
}

/// Result of [`Document::check_free_list`]. `problems` found before the
/// check stopped are kept even when it is incomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeListCheck {
    pub problems: Vec<FreeListProblem>,
    pub completeness: Completeness,
}

impl Document<'_> {
    /// The entry in effect for object number `object`.
    pub fn entry(&self, object: u32) -> Option<EffectiveEntry> {
        self.inventory
            .entry_as_of(self.selected, object)
            .map(|(revision, entry)| EffectiveEntry {
                entry: *entry,
                revision: revision_id(revision),
            })
    }

    /// Every entry in effect, by object number. Charges one work unit per
    /// entry visited, shadowed ones included.
    pub fn entries(
        &self,
        budget: &mut WorkBudget,
    ) -> Result<BTreeMap<u32, EffectiveEntry>, IncompleteReason> {
        let mut entries = BTreeMap::new();
        for revision in self
            .inventory
            .revisions
            .iter()
            .take(self.selected + 1)
            .rev()
        {
            for entry in revision.entries() {
                budget
                    .charge(BudgetKind::Work, 1)
                    .map_err(|e| IncompleteReason::BudgetExhausted { resource: e.kind })?;
                entries.entry(entry.object).or_insert(EffectiveEntry {
                    entry: *entry,
                    revision: revision_id(revision.index),
                });
            }
        }
        Ok(entries)
    }

    /// Checks that every free entry's `next` pointer leads to a free entry
    /// or to 0 (ISO 32000-1 §7.5.4). The 0.8 reference once accepted a
    /// pointer to an in-use object; this reports it.
    pub fn check_free_list(&self, budget: &mut WorkBudget) -> FreeListCheck {
        let entries = match self.entries(budget) {
            Ok(entries) => entries,
            Err(reason) => {
                return FreeListCheck {
                    problems: Vec::new(),
                    completeness: Completeness::Incomplete(reason),
                };
            }
        };
        let mut problems = Vec::new();
        for free in entries.values() {
            let EntryKind::Free { next } = free.entry.kind else {
                continue;
            };
            if next == 0 {
                continue;
            }
            let target = u32::try_from(next).ok().and_then(|n| entries.get(&n));
            match target.map(|t| t.entry.kind) {
                Some(EntryKind::Free { .. }) => {}
                Some(_) => problems.push(FreeListProblem::TargetInUse {
                    free: *free,
                    target: next,
                }),
                None => problems.push(FreeListProblem::TargetMissing {
                    free: *free,
                    target: next,
                }),
            }
        }
        FreeListCheck {
            problems,
            completeness: Completeness::Complete,
        }
    }
}

impl EffectiveEntry {
    /// The reference this entry defines (generation 0 for compressed).
    pub fn id(&self) -> ObjRef {
        self.entry.id()
    }
}
