//! What a store's layout and its choices are named by, in one place.

use crate::{Chunking, Codec};

/// The suffix a temporary file's name ends in.
pub(super) const TEMPORARY_SUFFIX: &str = ".tmp";

/// The directory loose objects are kept under, inside a store's root.
pub(super) const OBJECTS_DIR: &str = "obj";

/// The directory manifests are kept under, inside a store's root.
///
/// They are kept apart from the objects rather than beside them, because a manifest is what says
/// which chunks are spoken for: a cleanup can read the manifests and nothing else to tell a chunk
/// that is used from one nothing refers to.
pub(super) const MANIFEST_DIR: &str = "manifest";

/// The directory packs are kept under, inside a store's root.
pub(super) const PACKED_DIR: &str = "packed";

/// The directory tree nodes are kept under, inside a store's root.
///
/// A node is a tree's own bookkeeping rather than content a file stands for, so it is kept where a
/// file's content is not: a walk of the trees reads one directory, and a collecting that marks the
/// content of a version is not asked about the nodes while it marks it. The name is not `tree`
/// because a tree's own mark keeps its staged nodes in a file of that name, and a directory cannot
/// stand where a file does.
pub(super) const TREE_DIR: &str = "tree-index";

/// How many hex characters of a key name its first directory level.
pub(super) const SLICE_FIRST: usize = 2;

/// How many hex characters of a key name its second directory level.
pub(super) const SLICE_SECOND: usize = 2;

/// The codec content no rule recognises is written with, unless the store was told otherwise.
///
/// Content is written as it came in by default, for the same reason: compressing makes a store
/// smaller, so it is something a store is asked for, see
/// [`with_codec`](super::RorolalaStorage::with_codec).
pub(super) const DEFAULT_CODEC: Codec = Codec::Raw;

/// How many bytes one sample window holds when telling what content is.
///
/// The opening, middle and closing windows together are read when the content is larger than all
/// three, so a format whose payload sits behind its metadata is judged by its payload too.
pub(super) const SNIFF_LEN: usize = 8000;

/// The share of a sample that must be printable text for single-byte content to read as text.
pub(super) const TEXT_PRINTABLE_PERCENT: usize = 85;

/// How many presence lookups one run of lookups keeps going at a time.
///
/// A batch of keys and the chunks of one content are both a run of lookups that wait on the disk, so
/// they are run a few at a time rather than one after another. The number is bounded rather than the
/// run's own length: what is being asked about can be a content of thousands of chunks, and a store
/// that opened a file for every one of them at once would be a store that ran out of them. It bounds
/// a run and not the store, a batch of cut contents checks a run per content, so the work in flight
/// is a small fixed multiple of this rather than the number of chunks.
pub(super) const HOLDS_AT_ONCE: usize = 8;

/// Text at or above this many bytes is cut as well as compressed.
///
/// Compressing text pays wherever it is; cutting it needs enough of it for the manifest that
/// remembers the chunks to be worth having.
pub(super) const TEXT_CUT_FROM: usize = 4 * 1024;

/// The cut text is written with once it is big enough to cut.
///
/// Lines are what an edit moves, so the chunks are line-sized rather than file-sized: a few lines
/// changed in a large file then costs the chunks those lines fall in.
pub(super) const TEXT_CUT: Chunking = Chunking::Text {
    min: 1024,
    average: 4096,
    max: 16384,
};

/// Binary content at or above this many bytes is cut rather than kept whole.
///
/// Cutting needs enough content for the manifest that remembers the chunks to be worth having, so a
/// binary that would come out as a handful of chunks is cheaper kept whole. Text has its own, much
/// smaller threshold, because lines make even a small cut pay.
pub(super) const BINARY_CUT_FROM: usize = 256 * 1024;

/// A sample whose Shannon entropy reaches this many bits per byte is treated as already compressed.
pub(super) const HIGH_ENTROPY_BITS: f64 = 7.5;

/// High-entropy content at or above this size uses `MEDIUM_CUT` rather than `BINARY_CUT`.
pub(super) const MEDIUM_CUT_FROM: usize = 4 * 1024 * 1024;

/// High-entropy content at or above this size uses `LARGE_CUT`.
pub(super) const LARGE_CUT_FROM: usize = 64 * 1024 * 1024;

/// The cut high-entropy content from `MEDIUM_CUT_FROM` to `LARGE_CUT_FROM` is written with.
pub(super) const MEDIUM_CUT: Chunking = Chunking::Cdc {
    min: 64 * 1024,
    average: 256 * 1024,
    max: 1024 * 1024,
};

/// The cut high-entropy content at or above `LARGE_CUT_FROM` is written with.
pub(super) const LARGE_CUT: Chunking = Chunking::Cdc {
    min: 256 * 1024,
    average: 1024 * 1024,
    max: 4 * 1024 * 1024,
};

/// The cut binary content no policy claims is written with once it is big enough to cut.
///
/// Binary content is edited in place rather than rewritten from the start, so the cut finds its own
/// boundaries on the content instead of counting bytes: a fixed size would put every chunk after an
/// insertion out of step with the one before it. The sizes are chosen for what a chunk costs besides
/// its bytes, which is a 15-byte frame header, a 48-byte pack index record and a 40-byte manifest
/// record, about 0.13% of a chunk of 80 KiB.
pub(super) const BINARY_CUT: Chunking = Chunking::Cdc {
    min: 16 * 1024,
    average: 64 * 1024,
    max: 256 * 1024,
};

/// Which of the things a store keeps a pack holds.
///
/// A pack holds one kind, and the kinds are told apart by where their indexes sit, see
/// [`index_path`](super::RorolalaStorage::index_path), so an object and a manifest under one key are
/// two entries in two packs and neither is mistaken for the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum PackKind {
    /// An object: the content itself.
    Object,
    /// A manifest: how a chunked content was cut.
    Manifest,
    /// A tree node: one directory of a tree version.
    TreeIndex,
}

impl PackKind {
    /// Every kind a store keeps, in the order a walk of the store takes them.
    pub(super) const ALL: [Self; 3] = [Self::Object, Self::Manifest, Self::TreeIndex];
}
