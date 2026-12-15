//! Opening a document: one revision of a physically verified file.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};

use strictpdf_core::RevisionId;
use strictpdf_parser::{Header, Inventory, StructureLimits};

use crate::pages::PageTreeLimits;
use crate::resolve::Container;
use crate::trailer::EffectiveTrailer;

/// Which revision a [`Document`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RevisionPolicy {
    /// The newest revision: the document as a reader would see it.
    Latest,
    /// A specific revision, `0` being the original file.
    Exact(RevisionId),
}

/// Options for [`Document::open`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OpenOptions {
    /// Limits for re-parsing objects. Use the limits the inventory was built
    /// with, so that every object it accepted can be read again.
    pub limits: StructureLimits,
    /// Caps for page-tree walks; see [`Document::page_tree_limits`].
    pub page_tree: PageTreeLimits,
}

impl OpenOptions {
    pub const fn with_limits(mut self, limits: StructureLimits) -> Self {
        self.limits = limits;
        self
    }

    pub const fn with_page_tree_limits(mut self, limits: PageTreeLimits) -> Self {
        self.page_tree = limits;
        self
    }
}

/// A caller mistake when opening a document. Problems in the PDF itself are
/// never reported this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenError {
    /// The requested revision does not exist; `available` revisions do.
    NoSuchRevision {
        requested: RevisionId,
        available: usize,
    },
    /// The input is not the one the inventory was built from.
    InputMismatch,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchRevision {
                requested,
                available,
            } => write!(
                f,
                "revision {} requested, but the file has {available}",
                requested.0
            ),
            Self::InputMismatch => f.write_str("input does not match the inventory"),
        }
    }
}

impl std::error::Error for OpenError {}

/// One revision of a physically verified PDF file.
///
/// Borrows the input and its [`Inventory`]; everything derived from it lives
/// no longer than they do, so results cannot be mixed up between files.
/// Holds no state of higher layers (fonts, content limits, rule results).
pub struct Document<'a> {
    pub(crate) input: &'a [u8],
    pub(crate) inventory: &'a Inventory,
    pub(crate) selected: usize,
    pub(crate) limits: StructureLimits,
    pub(crate) page_tree: PageTreeLimits,
    pub(crate) trailer: EffectiveTrailer,
    /// Compressed members by (revision of their xref entry, object number):
    /// index into `inventory.compressed`.
    pub(crate) members: HashMap<(usize, u32), usize>,
    /// Decoded object streams by container offset.
    pub(crate) containers: Mutex<BTreeMap<usize, Arc<Container>>>,
}

impl fmt::Debug for Document<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("input_len", &self.input.len())
            .field("revision", &self.selected)
            .field("revisions", &self.inventory.revisions.len())
            .field("trailer", &self.trailer)
            .finish_non_exhaustive()
    }
}

impl<'a> Document<'a> {
    /// Opens revision `policy` of the file `input`, whose physical layout is
    /// `inventory`.
    ///
    /// Opening does no parsing beyond reading the trailers the inventory
    /// already holds; objects are read when they are resolved.
    pub fn open(
        input: &'a [u8],
        inventory: &'a Inventory,
        policy: RevisionPolicy,
        options: OpenOptions,
    ) -> Result<Self, OpenError> {
        let covered = inventory.regions.last().map_or(0, |region| region.span.end);
        if covered != input.len() || inventory.header.span.slice(input).is_none() {
            return Err(OpenError::InputMismatch);
        }
        let available = inventory.revisions.len();
        let selected = match policy {
            RevisionPolicy::Latest => available.checked_sub(1),
            RevisionPolicy::Exact(RevisionId(r)) => {
                usize::try_from(r).ok().filter(|r| *r < available)
            }
        }
        .ok_or(OpenError::NoSuchRevision {
            requested: match policy {
                RevisionPolicy::Exact(r) => r,
                RevisionPolicy::Latest => RevisionId(0),
            },
            available,
        })?;
        let trailer = EffectiveTrailer::derive(inventory, selected);
        let members = inventory
            .compressed
            .iter()
            .enumerate()
            .map(|(i, member)| ((member.revision, member.id.num), i))
            .collect();
        Ok(Self {
            input,
            inventory,
            selected,
            limits: options.limits,
            page_tree: options.page_tree,
            trailer,
            members,
            containers: Mutex::new(BTreeMap::new()),
        })
    }

    /// The selected revision.
    pub fn revision(&self) -> RevisionId {
        revision_id(self.selected)
    }

    /// How many revisions the file has.
    pub fn revision_count(&self) -> usize {
        self.inventory.revisions.len()
    }

    /// The file header (`%PDF-x.y`). It belongs to the original revision and
    /// applies to every revision.
    pub fn header(&self) -> &Header {
        &self.inventory.header
    }

    /// The trailer entries in effect for the selected revision.
    pub fn trailer(&self) -> &EffectiveTrailer {
        &self.trailer
    }

    /// True when the effective trailer has an `/Encrypt` entry (even a
    /// duplicated one). Strings and stream data are then encrypted, and
    /// StrictPDF does not decrypt them.
    pub fn is_encrypted(&self) -> bool {
        !self.trailer.encrypt.is_absent()
    }

    /// The bytes the document was opened on.
    pub fn input(&self) -> &'a [u8] {
        self.input
    }

    /// The physical inventory the document was opened on.
    pub fn inventory(&self) -> &'a Inventory {
        self.inventory
    }

    /// The same file, opened at another revision with the same options.
    /// For facts about the file's history, such as what an earlier
    /// trailer's references pointed to at the time.
    pub fn at_revision(&self, revision: RevisionId) -> Result<Document<'a>, OpenError> {
        Document::open(
            self.input,
            self.inventory,
            RevisionPolicy::Exact(revision),
            OpenOptions::default()
                .with_limits(self.limits)
                .with_page_tree_limits(self.page_tree),
        )
    }

    /// The page-tree caps the document was opened with, for callers of
    /// [`Document::page_tree`] that walk on the opener's behalf.
    pub fn page_tree_limits(&self) -> PageTreeLimits {
        self.page_tree
    }
}

/// Revision indexes come from an inventory capped far below `u32::MAX`.
pub(crate) fn revision_id(index: usize) -> RevisionId {
    RevisionId(u32::try_from(index).unwrap_or(u32::MAX))
}
