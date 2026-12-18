//! A strategy that cuts a Maya binary document at the boundaries of what it holds.
//!
//! A Maya binary file is a tree of IFF chunks. The top level holds the scene nodes, each node a
//! group of attributes, and the connection list a group of connection records. A save rewrites the
//! file from its first byte, so a cut by position moves everything after the first edit. A cut at
//! these inner boundaries keeps what the save did not touch: the nodes an edit leaves alone, the
//! connections a new node does not rewire. Those are the chunks a store already has.
//!
//! Nothing is decompressed. A leaf wider than a node run is cut on its content, because a mesh of a
//! hundred kilobytes holds no boundary the format names and the parts a save left alone are still
//! there; a smaller leaf is kept whole. What cannot be read as a Maya binary this policy understands
//! is not taken apart: it is cut into one piece, which is always a correct answer.

use std::ops::Range;

use crate::{Cdc, Chunker, Policy, Whole};

/// The tags that open a group: a form type and a list of child chunks.
const GROUPS: [&[u8; 4]; 8] = [
    b"FOR4", b"FOR8", b"LIS4", b"LIS8", b"CAT4", b"CAT8", b"PROP", b"PRO8",
];

/// The narrowest run of children a split group keeps together.
///
/// A node smaller than this is kept whole. The connection list and the nodes that carry animation
/// data are the groups this splits: they are the parts a save rewrites in place, and a chunk of a
/// few kilobytes keeps the manifest a small share of the store.
const MIN_RUN: usize = 2_048;

/// The widest run a split group emits.
///
/// An edit inside a node rewrites the run it lands in, so this bounds what one attribute change
/// costs. Past it, the run is cut at the next child boundary even without a content-defined hit.
const MAX_RUN: usize = 32_768;

/// The widest leaf kept whole.
///
/// A leaf has no boundaries the format names, so a cut inside one is a cut on its content. A leaf
/// of a few kilobytes is the part a save usually rewrites anyway, and a chunk per attribute would
/// pay more in manifests than it saves. A mesh of a hundred kilobytes or more is the case the node
/// cut cannot reach, and the case a content-defined cut inside the leaf wins.
const LEAF_SPLIT: usize = 65_536;

/// The bounds of the content-defined cut inside a leaf wider than `LEAF_SPLIT`.
const LEAF_MIN: u32 = 4_096;
const LEAF_AVERAGE: u32 = 16_384;
const LEAF_MAX: u32 = 131_072;

/// The low bits a child's mark must have clear to end a run.
///
/// A mark is a hash of the child's own bytes, so the same child ends a run in every version and in
/// every file, which is what keeps the runs after an insertion aligned. Sixteen children per cut,
/// with attribute and connection records of about a hundred bytes, gives runs of a few kilobytes.
const BOUNDARY_MASK: u64 = 0xF;

/// A strategy that cuts a Maya binary document at its scene nodes and the connection list.
#[derive(Debug, Clone, Copy, Default)]
pub struct MayaBasic;

impl Chunker for MayaBasic {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        document(content).map_or_else(
            || Whole.split(content),
            |spans| crate::spans::covering(content.len(), spans),
        )
    }
}

impl Policy for MayaBasic {
    const NAME: &'static str = "maya-binary-basic";
    const EXTENSIONS: &'static [&'static str] = &["mb"];

    fn recognizes(content: &[u8]) -> bool {
        let header = match content.get(..4) {
            Some(b"FOR8") => 16,
            Some(b"FOR4") => 8,
            _ => return false,
        };

        content.get(header..header + 4) == Some(b"Maya")
    }
}

/// One chunk of the file: its header start, its payload start and the end of its padding.
#[derive(Debug)]
struct Chunk {
    /// The first byte of the chunk's header.
    start: usize,
    /// The first byte after the header and the form type, where a group's children begin.
    body: usize,
    /// The first byte after the chunk's recorded payload, before its padding.
    payload: usize,
    /// The first byte after the chunk and the padding that belongs to it.
    end: usize,
    /// The form type of a group, and nothing for a leaf.
    form: Option<[u8; 4]>,
    /// The chunks a group holds, in file order.
    children: Vec<Self>,
}

impl Chunk {
    /// Whether this chunk holds children of its own.
    const fn is_group(&self) -> bool {
        self.form.is_some()
    }
}

/// The spans of the document's contents, or `None` when it does not read as one.
fn document(content: &[u8]) -> Option<Vec<(usize, usize)>> {
    let (wide, header): (bool, usize) = match content.get(..4)? {
        b"FOR8" => (true, 16),
        b"FOR4" => (false, 8),
        _ => return None,
    };

    let size = if wide {
        usize::try_from(read_u64(content, 8)?).ok()?
    } else {
        usize::try_from(read_u32(content, 4)?).ok()?
    };

    let end = header.checked_add(size)?;
    if end != content.len() || content.get(header..header + 4)? != b"Maya" {
        return None;
    }

    let nodes = children(content, header + 4, end, wide)?;
    let mut spans = Vec::new();
    for node in &nodes {
        node_span(content, node, &mut spans);
    }

    Some(spans)
}

/// The spans of one top-level node: the node whole, or its header and the runs inside it.
fn node_span(content: &[u8], node: &Chunk, spans: &mut Vec<(usize, usize)>) {
    if !node.is_group() || node.children.is_empty() || node.end - node.start <= MIN_RUN {
        spans.push((node.start, node.end));
    } else {
        split_group(content, node, spans);
    }
}

/// Takes a group apart: its header, then runs of whole children.
fn split_group(content: &[u8], group: &Chunk, spans: &mut Vec<(usize, usize)>) {
    if group.children.is_empty() {
        spans.push((group.start, group.end));
        return;
    }

    spans.push((group.start, group.body));

    let mut run: Option<(usize, usize)> = None;
    for child in &group.children {
        if child.is_group() && child.end - child.start > MAX_RUN {
            flush(&mut run, spans);
            split_group(content, child, spans);
            continue;
        }

        if !child.is_group() && child.end - child.start > LEAF_SPLIT {
            flush(&mut run, spans);
            split_leaf(content, child, spans);
            continue;
        }

        let start = run.map_or(child.start, |(start, _)| start);
        let end = child.end;
        run = Some((start, end));

        let size = end - start;
        if (boundary(content, child) && size >= MIN_RUN) || size >= MAX_RUN {
            flush(&mut run, spans);
        }
    }
    flush(&mut run, spans);

    if let Some(last) = group.children.last().filter(|last| last.end < group.end) {
        spans.push((last.end, group.end));
    }
}

/// Cuts a leaf too wide to keep whole, on its content rather than on its structure.
fn split_leaf(content: &[u8], leaf: &Chunk, spans: &mut Vec<(usize, usize)>) {
    let payload = content.get(leaf.body..leaf.payload).unwrap_or_default();
    let ranges = Cdc::new(LEAF_MIN, LEAF_AVERAGE, LEAF_MAX).split(payload);
    let Some((first, rest)) = ranges.split_first() else {
        spans.push((leaf.start, leaf.end));
        return;
    };

    // The leaf's header and its first content range are one chunk: a twenty-byte chunk of its own
    // would cost more in the manifest than the header is worth.
    spans.push((leaf.start, leaf.body + first.end));
    for range in rest {
        spans.push((leaf.body + range.start, leaf.body + range.end));
    }

    if let Some(last) = spans.last_mut().filter(|last| last.1 < leaf.end) {
        last.1 = leaf.end;
    }
}

/// Ends the run being collected, when there is one.
fn flush(run: &mut Option<(usize, usize)>, spans: &mut Vec<(usize, usize)>) {
    if let Some(range) = run.take() {
        spans.push(range);
    }
}

/// Whether a child's own bytes mark the end of a run.
fn boundary(content: &[u8], chunk: &Chunk) -> bool {
    content
        .get(chunk.start..chunk.end)
        .is_some_and(|bytes| mark(bytes) & BOUNDARY_MASK == 0)
}

/// A stable mark of the bytes a child holds.
///
/// The hash is taken over the child's own bytes, header included, so an unchanged child marks the
/// same place in every version. The final mix spreads the bits the mask reads: a plain FNV-1a
/// leaves the low bits of short, similar records clustered.
fn mark(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^ (hash >> 33)
}

/// The children of a group, in file order, or `None` when the stream does not read as chunks.
fn children(content: &[u8], mut at: usize, end: usize, wide: bool) -> Option<Vec<Chunk>> {
    let header = if wide { 16 } else { 8 };
    let mut out = Vec::new();

    while at + header <= end {
        let tag: [u8; 4] = content.get(at..at + 4)?.try_into().ok()?;
        let size = if wide {
            usize::try_from(read_u64(content, at + 8)?).ok()?
        } else {
            usize::try_from(read_u32(content, at + 4)?).ok()?
        };

        let body = at.checked_add(header)?;
        let payload = body.checked_add(size)?;
        if payload > end {
            return None;
        }

        if GROUPS.contains(&&tag) {
            if size < 4 {
                return None;
            }
            let form: [u8; 4] = content.get(body..body + 4)?.try_into().ok()?;
            let child_wide = match &tag {
                b"FOR8" | b"LIS8" | b"CAT8" | b"PRO8" => true,
                b"FOR4" | b"LIS4" | b"CAT4" | b"PROP" => false,
                _ => wide,
            };
            let child_end = body.checked_add(4)?;
            let children = children(content, child_end, payload, child_wide)?;
            let slot = body.checked_add(align(size, 4))?;
            if slot > end {
                return None;
            }
            out.push(Chunk {
                start: at,
                body: child_end,
                payload,
                end: slot,
                form: Some(form),
                children,
            });
            at = slot;
        } else {
            let slot = body.checked_add(align(size, if wide { 8 } else { 4 }))?;
            if slot > end {
                return None;
            }
            out.push(Chunk {
                start: at,
                body,
                payload,
                end: slot,
                form: None,
                children: Vec::new(),
            });
            at = slot;
        }
    }

    // A group may end in a few bytes of padding, which belong to it and to no child. Anything
    // longer is a stream this parser does not understand.
    if end - at > 7 {
        return None;
    }

    Some(out)
}

/// `size` rounded up to a multiple of `align`.
const fn align(size: usize, align: usize) -> usize {
    size.div_ceil(align) * align
}

/// A big-endian `u32` at `at`.
fn read_u32(content: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 4] = content.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

/// A big-endian `u64` at `at`.
fn read_u64(content: &[u8], at: usize) -> Option<u64> {
    let bytes: [u8; 8] = content.get(at..at + 8)?.try_into().ok()?;
    Some(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use crate::Chunker;

    use super::MayaBasic;

    /// A leaf chunk in the wide layout, its padding included.
    fn leaf(tag: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&tag);
        out.extend_from_slice(&0_u32.to_be_bytes());
        out.extend_from_slice(&u64::try_from(payload.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(payload);
        while out.len() % 8 != 0 {
            out.push(0);
        }
        out
    }

    /// A wide group holding already built children.
    fn group(tag: [u8; 4], form: [u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut payload = Vec::new();
        payload.extend_from_slice(&form);
        for child in children {
            payload.extend_from_slice(child);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&tag);
        out.extend_from_slice(&0_u32.to_be_bytes());
        out.extend_from_slice(&u64::try_from(payload.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&payload);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out
    }

    /// A complete file: a `FOR8` Maya form holding `nodes`.
    fn maya(nodes: &[Vec<u8>]) -> Vec<u8> {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"Maya");
        for node in nodes {
            payload.extend_from_slice(node);
        }

        let mut out = Vec::new();
        out.extend_from_slice(b"FOR8");
        out.extend_from_slice(&0_u32.to_be_bytes());
        out.extend_from_slice(&u64::try_from(payload.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&payload);
        out
    }

    /// A node with `count` attributes, large enough to be cut into runs.
    fn animated(count: usize, seed: u8) -> Vec<u8> {
        let children: Vec<Vec<u8>> = (0..count)
            .map(|index| {
                let byte = u8::try_from(index % 256).unwrap_or(0);
                let mut payload = vec![byte, seed];
                payload.resize(64, seed);
                leaf(*b"DBLE", &payload)
            })
            .collect();

        group(*b"FOR8", *b"XFRM", &children)
    }

    /// A connection list: a `LIS8` form holding a `FOR8` form of connection records.
    fn connections(count: usize) -> Vec<u8> {
        let records: Vec<Vec<u8>> = (0..count)
            .map(|index| {
                let byte = u8::try_from(index % 256).unwrap_or(0);
                let mut payload = vec![byte];
                payload.resize(48, 0);
                leaf(*b"CWFL", &payload)
            })
            .collect();

        group(*b"LIS8", *b"CONS", &[group(*b"FOR8", *b"CONN", &records)])
    }

    /// Whether the ranges are ordered, do not overlap, and cover `len` bytes exactly.
    fn covers(ranges: &[Range<usize>], len: usize) -> bool {
        let mut at = 0;
        for range in ranges {
            if range.start != at || range.end < range.start {
                return false;
            }
            at = range.end;
        }
        at == len
    }

    /// The content the ranges name, put back together.
    fn assembled(content: &[u8], ranges: &[Range<usize>]) -> Vec<u8> {
        let mut out = Vec::new();
        for range in ranges {
            out.extend_from_slice(&content[range.clone()]);
        }
        out
    }

    #[test]
    fn a_document_is_cut_into_ranges_that_put_it_back() {
        let content = maya(&[
            group(*b"FOR8", *b"XFRM", &[leaf(*b"CREA", b"untouched")]),
            animated(64, 1),
            connections(100),
        ]);
        let ranges = MayaBasic.split(&content);

        assert!(covers(&ranges, content.len()));
        assert_eq!(assembled(&content, &ranges), content);
    }

    #[test]
    fn the_same_document_is_cut_the_same_way_twice() {
        let content = maya(&[animated(64, 1), connections(100)]);

        assert_eq!(MayaBasic.split(&content), MayaBasic.split(&content));
    }

    #[test]
    fn a_node_the_edit_did_not_touch_is_the_same_chunk() {
        let untouched = group(*b"FOR8", *b"XFRM", &[leaf(*b"CREA", b"untouched")]);
        let before = maya(&[untouched.clone(), animated(64, 1)]);
        let after = maya(&[untouched.clone(), animated(64, 2)]);

        let chunk = 20..20 + untouched.len();

        assert!(MayaBasic.split(&before).contains(&chunk));
        assert!(MayaBasic.split(&after).contains(&chunk));
    }

    #[test]
    fn a_large_node_is_cut_into_more_than_one_run() {
        let node = animated(64, 1);
        let content = maya(std::slice::from_ref(&node));
        let ranges = MayaBasic.split(&content);

        let inside = ranges
            .iter()
            .filter(|range| range.start >= 20 && range.end <= 20 + node.len())
            .count();

        assert!(inside > 1, "{inside}");
    }

    #[test]
    fn a_connection_list_is_cut_between_its_records() {
        let list = connections(200);
        let content = maya(std::slice::from_ref(&list));
        let ranges = MayaBasic.split(&content);

        let inside = ranges
            .iter()
            .filter(|range| range.start >= 20 && range.end <= 20 + list.len())
            .count();

        assert!(inside > 1, "{inside}");
    }

    #[test]
    fn a_leaf_wider_than_the_split_is_cut_on_its_content() {
        let mut state = 0x9e37_79b9_u32;
        let payload: Vec<u8> = (0..100_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                u8::try_from(state & 0xFF).unwrap_or(0)
            })
            .collect();
        let big = leaf(*b"MESH", &payload);
        let content = maya(&[group(*b"FOR8", *b"DMSH", std::slice::from_ref(&big))]);
        let ranges = MayaBasic.split(&content);

        assert!(covers(&ranges, content.len()));
        assert_eq!(assembled(&content, &ranges), content);

        let start = 40;
        let end = start + big.len();
        let inside = ranges
            .iter()
            .filter(|range| range.start >= start && range.end <= end)
            .count();

        assert!(inside > 1, "{inside}");
    }

    #[test]
    fn what_does_not_read_as_a_document_is_one_chunk() {
        let content = b"not a maya document";

        assert_eq!(MayaBasic.split(content), std::vec![0..content.len()]);
    }

    #[test]
    fn a_truncated_document_is_one_chunk() {
        let mut content = maya(&[group(*b"FOR8", *b"XFRM", &[leaf(*b"CREA", b"name")])]);
        content.pop();

        assert_eq!(MayaBasic.split(&content), std::vec![0..content.len()]);
    }

    #[test]
    fn nothing_is_still_one_chunk() {
        assert_eq!(MayaBasic.split(b""), std::vec![0..0]);
    }
}
