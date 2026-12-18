use std::ops::Range;

/// How content is cut into chunks before it is written.
///
/// Cutting is a **write-time** choice and nothing else. What a chunked entry records is the
/// ordered list of the chunks it was made of, the manifest a store keeps, which says nothing
/// about how the cuts were found. So content cut by *any* chunker reads back the same:
/// a fixed-size one, a content-defined one, or one that does not exist yet. That is what makes
/// the boundary algorithm free to change, and free to be chosen later.
///
/// A chunker must be **deterministic**: the same content cuts the same way every time. Anything
/// else would give the same file two different manifests on two writes, and the store would hold
/// the same content twice under one key.
///
/// Chunking is not remembered anywhere: a reader reassembles from the manifest alone, so a
/// chunker that was used to write yesterday's objects does not have to exist to read them.
///
/// `Send` and `Sync` because the table of policies is a `static` and a store is written from more
/// than one task: a cut keeps nothing between calls, so both bounds are free for anything that obeys
/// the one rule above.
pub trait Chunker: Send + Sync {
    /// The ranges of `content` that are stored as chunks of their own.
    ///
    /// The ranges are in order, do not overlap, and cover all of `content`, so concatenating the
    /// pieces they name gives `content` back exactly. Content that is empty is covered by
    /// nothing, so an empty content may cut into no chunks at all, which a store lays down as an
    /// empty object, exactly as it lays down any content that is not cut.
    fn split(&self, content: &[u8]) -> Vec<Range<usize>>;
}

/// A chunker that never cuts: the whole content is one chunk.
///
/// One chunk is what an entry that was not cut is made of, and a store lays that down as a single
/// object rather than a manifest, so this is also the answer to "cut nothing".
#[derive(Debug, Clone, Copy, Default)]
pub struct Whole;

impl Chunker for Whole {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        std::iter::once(0..content.len()).collect()
    }
}

/// A chunker that cuts every `size` bytes.
///
/// Cutting by position is the cheapest cut there is, and it is often enough for content that is
/// written once and read whole. It is also the cut that ages worst: inserting a byte in the
/// middle of a file shifts everything after it, so every later chunk is a chunk that was not
/// there before, see [`Cdc`] for the cut that does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixed {
    /// How many bytes each chunk holds, bar the last.
    size: u32,
}

impl Fixed {
    /// A chunker cutting every `size` bytes.
    #[must_use]
    pub const fn new(size: u32) -> Self {
        Self { size }
    }

    /// How many bytes each chunk holds, bar the last.
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }
}

impl Chunker for Fixed {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        // A size of nothing would cut forever without getting anywhere, so it is read as one.
        let size = (self.size as usize).max(1);
        let len = content.len();

        (0..len)
            .step_by(size)
            .map(|start| start..(start + size).min(len))
            .collect()
    }
}

/// A chunker that cuts where the content says so.
///
/// The cut points come from a rolling hash of the bytes rather than from how far along they are,
/// so inserting or removing something in the middle of a file only disturbs the chunk it lands
/// in: the chunks around it are found in the same places they were before. That is what makes
/// editing a large file cheap to store again, and why a content-defined cut is worth its cost
/// where a [`Fixed`] one is not.
///
/// `average` is how far past `min` a cut is sought, rounded up to a power of two by the cut, so a
/// chunk tends towards `min` plus `average`. The cut uses a normalized gear hash: before the
/// target length it requires more zero bits, and after it fewer, which keeps chunk sizes closer
/// together than a single mask does. `min` and `max` bound how small and how large a chunk may
/// get. None of them is written down anywhere, a reader reassembles from the manifest, so they
/// may be tuned, or the whole algorithm replaced, without a store having to be rewritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cdc {
    /// The smallest a chunk may be.
    min: u32,
    /// How far past `min` a cut is sought, before rounding up to a power of two.
    average: u32,
    /// The largest a chunk may be.
    max: u32,
}

impl Cdc {
    /// A chunker cutting on content, tending towards `average` and staying within `min` and
    /// `max`.
    #[must_use]
    pub const fn new(min: u32, average: u32, max: u32) -> Self {
        Self { min, average, max }
    }

    /// The smallest a chunk may be.
    #[must_use]
    pub const fn min(&self) -> u32 {
        self.min
    }

    /// The interval after `min` a cut is sought over, before rounding.
    #[must_use]
    pub const fn average(&self) -> u32 {
        self.average
    }

    /// The largest a chunk may be.
    #[must_use]
    pub const fn max(&self) -> u32 {
        self.max
    }
}

impl Chunker for Cdc {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        let len = content.len();

        // A bound of nothing would read as "never cut" or "never stop", so the bounds are held to
        // something a cut can actually respect: no more than `max` bytes a chunk, and progress
        // that always ends.
        let max = (self.max as usize).max(1);
        let min = (self.min as usize).min(max);
        let target = target_for(self.average);
        let normal = min.saturating_add(target).min(max);

        // Normalized chunking: a cut is rare before the target and common after it, so chunk sizes
        // cluster around the target instead of spreading geometrically.
        let mask = u64::from(self.average).max(1).next_power_of_two() - 1;
        let hard = (mask << 1) | 1;
        let easy = mask >> 1;

        let mut cuts = Vec::new();
        let mut start = 0;

        while start < len {
            let limit = start.saturating_add(max).min(len);
            let mut hash = 0_u64;
            let mut end = limit;
            let mut position = start;

            while position < limit {
                hash = (hash << 1).wrapping_add(GEAR[usize::from(content[position])]);
                position += 1;

                if position - start >= min {
                    let selected = if position - start < normal {
                        hard
                    } else {
                        easy
                    };
                    if hash & selected == 0 {
                        end = position;
                        break;
                    }
                }
            }

            cuts.push(start..end);
            start = end;
        }

        cuts
    }
}

/// A chunker that cuts text at the ends of its lines.
///
/// The cuts are found the way [`Cdc`] finds them, a rolling hash over the bytes, but each one is
/// moved on to the next end of line, so what a chunk holds is whole lines. That is what makes a
/// chunk the thing an edit actually moves: lines are added, changed and dropped whole, so the lines
/// either side of an edit are the same lines, and therefore the same bytes, and therefore the same
/// chunk, in this version of the file, in another one, or in another file altogether.
///
/// Text is also where a small cut pays for itself: a few lines changed in a large file costs the
/// chunks those lines fall in rather than the file, which is why the sizes below are small.
///
/// `min`, `average` and `max` bound the cuts the way [`Cdc`]'s do. A cut is moved on to the end of
/// the line it lands in, so a chunk may run past `max` to reach a line end; a line with more than
/// `max` still to run is cut through instead, which is what keeps a file of one enormous line (a
/// minified script, a single-line JSON) from becoming one chunk of its whole length. No chunk is
/// longer than twice `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    /// The smallest a chunk may be.
    min: u32,
    /// How far past `min` a cut is sought, before rounding up to a power of two.
    average: u32,
    /// The largest a chunk may be, bar the line a cut is moved on to.
    max: u32,
}

impl Text {
    /// A chunker cutting at line ends, tending towards `average` and bounded by `min` and `max` the
    /// way [`Cdc`] is.
    #[must_use]
    pub const fn new(min: u32, average: u32, max: u32) -> Self {
        Self { min, average, max }
    }

    /// The smallest a chunk may be.
    #[must_use]
    pub const fn min(&self) -> u32 {
        self.min
    }

    /// The interval after `min` a cut is sought over, before rounding.
    #[must_use]
    pub const fn average(&self) -> u32 {
        self.average
    }

    /// The largest a chunk may be, bar the line a cut is moved on to.
    #[must_use]
    pub const fn max(&self) -> u32 {
        self.max
    }
}

impl Chunker for Text {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        // The cuts are found as content of this kind would find them, and then each is moved on to
        // the end of the line it landed in: a chunk that began or ended in the middle of a line
        // would be a chunk that the same lines could not share.
        //
        // A line with more than `max` still to run is the one case the move does not wait for: it is
        // cut through at `max` instead. Without that, one enormous line (a minified script, a
        // single-line JSON) would carry the first cut to the end of the file and leave the content
        // as one chunk, which is the `Whole` cut this is meant to improve on.
        let layout = text_layout(content);
        let cuts = text_cuts(content, layout, self.min, self.average, self.max);
        let max = (self.max as usize).max(1);
        let mut ranges = Vec::with_capacity(cuts.len());
        let mut at = 0_usize;

        for cut in cuts.iter().take(cuts.len().saturating_sub(1)) {
            let line_end = line_end_after(content, cut.end, layout);
            let end = if line_end.saturating_sub(cut.end) > max {
                at.saturating_add(max).min(content.len())
            } else {
                line_end
            };

            if end > at {
                ranges.push(at..end);
                at = end;
            }
        }

        if at < content.len() {
            ranges.push(at..content.len());
        }

        ranges
    }
}

/// The content-defined cuts for text, taken over one byte per code unit for wide encodings.
///
/// Wide encodings carry zero bytes in fixed positions for ASCII-range text, which would leave a
/// rolling hash over every byte with too few low bits changing for a cut to land. Hashing the
/// meaningful byte of each code unit keeps the cuts content-defined and maps them back to byte
/// offsets; the bounds are scaled to code units so a chunk still aims at the same byte size.
fn text_cuts(
    content: &[u8],
    layout: TextLayout,
    min: u32,
    average: u32,
    max: u32,
) -> Vec<Range<usize>> {
    if layout.width == 1 {
        return Cdc::new(min, average, max).split(content);
    }

    let width = layout.width;
    let data = &content[layout.start.min(content.len())..];
    let units = data.len() / width;
    let scale = |value: u32| (value as usize / width).max(1);
    let reduced: Vec<u8> = data
        .chunks_exact(width)
        .take(units)
        .map(|unit| {
            if layout.little_endian {
                unit[0]
            } else {
                unit[width - 1]
            }
        })
        .collect();
    let bounds = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);

    Cdc::new(
        bounds(scale(min)),
        bounds(scale(average)),
        bounds(scale(max)),
    )
    .split(&reduced)
    .into_iter()
    .map(|range| {
        let start = layout.start + range.start * width;
        let end = layout.start + range.end * width;
        start..end
    })
    .collect()
}

/// The byte width and byte order a text's line endings use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextLayout {
    /// How many bytes one code unit takes.
    width: usize,
    /// Whether the code unit is little-endian.
    little_endian: bool,
    /// How many leading bytes a byte-order mark takes.
    start: usize,
}

/// Where the first line that ends at or after `from` ends.
///
/// A line ends after its newline, and a stretch with no newline in it is one line to the end of the
/// content. A UTF-16 or UTF-32 newline is a code unit of its own, so the search stays on code unit
/// boundaries after any byte-order mark.
fn line_end_after(content: &[u8], from: usize, layout: TextLayout) -> usize {
    if layout.width == 1 {
        return content
            .get(from..)
            .and_then(|rest| rest.iter().position(|byte| *byte == b'\n'))
            .map_or(content.len(), |at| from + at + 1);
    }

    let mut pattern = [0_u8; 4];
    if layout.little_endian {
        pattern[0] = b'\n';
    } else {
        pattern[layout.width - 1] = b'\n';
    }
    let newline = &pattern[..layout.width];
    let mut at = from.max(layout.start);

    while at + layout.width <= content.len() {
        let remainder = (at - layout.start) % layout.width;
        if remainder != 0 {
            at += layout.width - remainder;
            continue;
        }

        if &content[at..at + layout.width] == newline {
            return at + layout.width;
        }
        at += layout.width;
    }

    content.len()
}

/// The layout a text's line endings use, taken from its byte-order mark or its zero-byte pattern.
///
/// A byte-order mark decides at once. Without one, ASCII-range UTF-16 and UTF-32 leave zero bytes
/// in fixed positions, which a sample of the opening separates from single-byte text and from
/// binary that merely happens to contain zero bytes.
fn text_layout(content: &[u8]) -> TextLayout {
    const SINGLE: TextLayout = TextLayout {
        width: 1,
        little_endian: true,
        start: 0,
    };

    if content.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return TextLayout {
            width: 4,
            little_endian: true,
            start: 4,
        };
    }
    if content.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return TextLayout {
            width: 4,
            little_endian: false,
            start: 4,
        };
    }
    if content.starts_with(&[0xFF, 0xFE]) {
        return TextLayout {
            width: 2,
            little_endian: true,
            start: 2,
        };
    }
    if content.starts_with(&[0xFE, 0xFF]) {
        return TextLayout {
            width: 2,
            little_endian: false,
            start: 2,
        };
    }

    let sample = &content[..content.len().min(512)];
    if patterned(sample, 4, true) {
        return TextLayout {
            width: 4,
            little_endian: true,
            start: 0,
        };
    }
    if patterned(sample, 4, false) {
        return TextLayout {
            width: 4,
            little_endian: false,
            start: 0,
        };
    }
    if patterned(sample, 2, true) {
        return TextLayout {
            width: 2,
            little_endian: true,
            start: 0,
        };
    }
    if patterned(sample, 2, false) {
        return TextLayout {
            width: 2,
            little_endian: false,
            start: 0,
        };
    }

    SINGLE
}

/// Whether `sample` reads as fixed-width text with zero bytes in the expected positions.
fn patterned(sample: &[u8], width: usize, little_endian: bool) -> bool {
    let units = sample.len() / width;
    if units < 8 {
        return false;
    }

    let mut text_units = 0_usize;
    for unit in sample.chunks_exact(width) {
        let (value, zeros) = if little_endian {
            (&unit[0], &unit[1..])
        } else {
            (&unit[width - 1], &unit[..width - 1])
        };

        if zeros.iter().all(|byte| *byte == 0) && printable(*value) {
            text_units += 1;
        }
    }

    text_units * 5 >= units * 4
}

/// Whether `byte` is one a text in ASCII range carries, newline and tab included.
const fn printable(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r' || byte == b'\t' || (byte >= 0x20 && byte <= 0x7E)
}

/// The distance past `min` a cut aims for, rounded up to a power of two.
fn target_for(average: u32) -> usize {
    usize::try_from(u64::from(average).max(1).next_power_of_two()).unwrap_or(usize::MAX)
}

/// The table a byte contributes to the rolling hash.
///
/// It is fixed per byte value, so the same bytes always cut in the same places: a chunker that
/// answered differently on another day would give one file two different manifests. The values
/// are `splitmix64` rounds of the byte, built at compile time, which keeps the hot loop a table
/// lookup rather than two 64-bit multiplications per byte.
const GEAR: [u64; 256] = gear_table();

/// Builds [`GEAR`] from every byte value.
const fn gear_table() -> [u64; 256] {
    let mut table = [0_u64; 256];
    let mut byte = 0_usize;

    while byte < 256 {
        let mut mixed = (byte as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        table[byte] = mixed ^ (mixed >> 31);
        byte += 1;
    }

    table
}

/// How content is to be cut into chunks before it is written.
///
/// This is the choice, where [`Chunker`] is the doing: it says *which* cut a write will use, and
/// it is what a backend's algorithm choice carries. Since the boundary algorithm is never
/// recorded, a reader reassembles from the manifest alone, adding one is adding a variant here
/// and nothing else, and nothing already written changes.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Chunking {
    /// The content is not cut: it is stored as one chunk.
    #[default]
    Whole,
    /// The content is cut every `size` bytes.
    Fixed {
        /// How many bytes each chunk holds, bar the last.
        size: u32,
    },
    /// The content is cut where the content says so.
    Cdc {
        /// The smallest a chunk may be.
        min: u32,
        /// How far past `min` a cut is sought, rounded up to a power of two.
        average: u32,
        /// The largest a chunk may be.
        max: u32,
    },
    /// The content is cut at the ends of its lines, so that what a chunk holds is whole lines.
    ///
    /// A line longer than `max` is cut through rather than waited for, since its end may be the end
    /// of a file that has only the one line.
    ///
    /// This is the cut for text, see [`Text`](crate::Text), and it is what makes an edit to a
    /// few lines cost those lines rather than the file: the lines around them are the same bytes
    /// they were, so they are chunks the store already has.
    Text {
        /// The smallest a chunk may be.
        min: u32,
        /// How far past `min` a cut is sought, rounded up to a power of two.
        average: u32,
        /// The largest a chunk may be, bar the line a cut is moved on to.
        max: u32,
    },
    /// The content is cut at the boundaries of the members it is packed of.
    ///
    /// This is the cut for content that is a container of other content, a `.zip`, and what
    /// `.docx`, `.pptx`, `.xlsx`, `.odt`, `.jar` and `.apk` are, see [`Zip`](crate::Zip). Cutting
    /// there rather than on content is what makes an edit to one member leave every member it did
    /// not touch exactly as it was: a member the writer did not rewrite is a chunk the store
    /// already has, so the edit adds one chunk rather than the whole container.
    ///
    /// Nothing is unpacked: a member is stored as the bytes it already is, so what comes back out
    /// is what went in byte for byte, and a member that would unpack to something enormous is never
    /// opened to find out.
    Zip,
    /// The content is cut by a policy: a strategy this build carries, named.
    ///
    /// What is carried is the name and not the cut. A chunker answers with ranges and has nothing to
    /// serialise, so naming one keeps this a `Copy` value, and the table it names is resolved when
    /// the cut is made, see [`policy`](crate::policy).
    ///
    /// A name that names nothing is cut whole rather than refused: `split` answers with ranges and
    /// cannot fail, so it is total. Every path that *chooses* a policy resolves the name through the
    /// table first and refuses an unknown one there, where there is somewhere to report it.
    Policy(&'static str),
}

impl Chunker for Chunking {
    fn split(&self, content: &[u8]) -> Vec<Range<usize>> {
        match *self {
            Self::Whole => Whole.split(content),
            Self::Fixed { size } => Fixed::new(size).split(content),
            Self::Cdc { min, average, max } => Cdc::new(min, average, max).split(content),
            Self::Text { min, average, max } => Text::new(min, average, max).split(content),
            Self::Zip => crate::Zip.split(content),
            Self::Policy(name) => crate::policy(name).map_or_else(
                || Whole.split(content),
                |found| found.chunker.split(content),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::ops::Range;

    use super::{Cdc, Chunker as _, Chunking, Fixed, Text, Whole};

    /// Content that does not repeat itself, so a cut can only come from the bytes.
    fn content(len: usize) -> Vec<u8> {
        let mut state = 0x1234_5678_9ABC_DEF0_u64;

        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                state.to_le_bytes()[4]
            })
            .collect()
    }

    /// Whether the ranges are in order, do not overlap, and cover `len` bytes exactly.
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

    #[test]
    fn the_whole_chunker_covers_everything_in_one_chunk() {
        let ranges = Whole.split(b"abc");

        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..3);
    }

    #[test]
    fn a_fixed_chunker_cuts_at_the_size_and_keeps_the_last_short() {
        let ranges = Fixed::new(4).split(b"0123456789");
        let sizes: Vec<usize> = ranges.iter().map(Range::len).collect();

        assert_eq!(sizes, [4, 4, 2]);
        assert!(covers(&ranges, 10));
    }

    #[test]
    fn a_content_defined_chunker_cuts_within_its_bounds_and_covers_everything() {
        let content = content(100_000);
        let ranges = Cdc::new(64, 256, 1024).split(&content);

        assert!(covers(&ranges, content.len()));
        for range in &ranges {
            assert!(range.len() >= 64, "{range:?}");
            assert!(range.len() <= 1024, "{range:?}");
        }
    }

    #[test]
    fn a_content_defined_chunker_clusters_chunks_near_its_target() {
        let content = content(1 << 20);
        let chunker = Cdc::new(1024, 4096, 16_384);
        let ranges = chunker.split(&content);
        let sizes: Vec<usize> = ranges.iter().map(Range::len).collect();
        let mean = sizes.iter().sum::<usize>() / sizes.len();
        let maxed = sizes.iter().filter(|&&size| size == 16_384).count();

        assert!(covers(&ranges, content.len()));
        assert!((4_096..=8_192).contains(&mean), "mean {mean}");
        assert!(maxed * 20 <= sizes.len(), "{maxed} chunks hit the maximum");
    }

    #[test]
    fn a_content_defined_chunker_finds_the_same_cuts_twice() {
        let content = content(4096);
        let chunker = Cdc::new(32, 128, 512);

        // A chunker that answered differently on another day would give one file two manifests.
        assert_eq!(chunker.split(&content), chunker.split(&content));
    }

    #[test]
    fn an_insertion_only_disturbs_the_chunks_it_lands_between() {
        let content = content(50_000);
        let chunker = Cdc::new(64, 256, 1024);

        let before: Vec<&[u8]> = chunker
            .split(&content)
            .iter()
            .map(|range| &content[range.clone()])
            .collect();

        let mut edited = content.clone();
        edited.insert(25_000, 0xAB);
        let after: Vec<&[u8]> = chunker
            .split(&edited)
            .iter()
            .map(|range| &edited[range.clone()])
            .collect();

        // Cutting on content is what makes an edit cheap: everything before it is untouched, and
        // everything after lines up again, so only the chunk the insertion landed in is new.
        let kept = before.iter().filter(|chunk| after.contains(chunk)).count();

        assert!(
            kept + 2 >= before.len(),
            "{kept} of {} chunks kept",
            before.len()
        );
    }

    /// Text of the lines from `from` up to `to`, which is what a cut for text has to cut.
    fn lines(from: usize, to: usize) -> Vec<u8> {
        use std::fmt::Write as _;

        let mut text = String::new();
        for line in from..to {
            writeln!(text, "line {line}").expect("writing to a `String` cannot fail");
        }

        text.into_bytes()
    }

    /// Encodes ASCII text as UTF-16 or UTF-32, with an optional byte-order mark.
    fn encode_text(text: &str, width: usize, little_endian: bool, bom: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        if bom {
            match (width, little_endian) {
                (2, true) => bytes.extend_from_slice(&[0xFF, 0xFE]),
                (2, false) => bytes.extend_from_slice(&[0xFE, 0xFF]),
                (4, true) => bytes.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]),
                (4, false) => bytes.extend_from_slice(&[0x00, 0x00, 0xFE, 0xFF]),
                _ => {}
            }
        }

        for &byte in text.as_bytes() {
            let mut unit = [0_u8; 4];
            if little_endian {
                unit[0] = byte;
            } else {
                unit[width - 1] = byte;
            }
            bytes.extend_from_slice(&unit[..width]);
        }

        bytes
    }

    /// Lines from `from` up to `to`, encoded in the chosen text width.
    fn encoded_lines(
        from: usize,
        to: usize,
        width: usize,
        little_endian: bool,
        bom: bool,
    ) -> Vec<u8> {
        let lines = lines(from, to);
        let text = String::from_utf8(lines).expect("lines are ASCII");
        encode_text(&text, width, little_endian, bom)
    }

    #[test]
    fn a_text_chunker_cuts_utf16_and_utf32_at_line_ends() {
        for (width, little_endian, bom) in [
            (2, true, true),
            (2, false, true),
            (4, true, true),
            (4, false, true),
            (2, true, false),
            (4, false, false),
        ] {
            let content = encoded_lines(0, 2000, width, little_endian, bom);
            let chunker = Text::new(64, 256, 1024);
            let ranges = chunker.split(&content);
            let mut newline = [0_u8; 4];
            if little_endian {
                newline[0] = b'\n';
            } else {
                newline[width - 1] = b'\n';
            }

            assert!(
                covers(&ranges, content.len()),
                "{width} {little_endian} {bom}"
            );
            assert_eq!(
                chunker.split(&content),
                ranges,
                "{width} {little_endian} {bom}"
            );
            for range in ranges.iter().take(ranges.len().saturating_sub(1)) {
                assert!(
                    content[range.clone()].ends_with(&newline[..width]),
                    "{width} {little_endian} {bom}: {range:?}"
                );
            }

            let before: Vec<&[u8]> = ranges.iter().map(|range| &content[range.clone()]).collect();
            let mut text = String::new();
            for line in 0..1000 {
                let _ = writeln!(text, "line {line}");
            }
            text.push_str("a line that was added\n");
            for line in 1000..2000 {
                let _ = writeln!(text, "line {line}");
            }
            let after = encode_text(&text, width, little_endian, bom);
            let after_ranges = chunker.split(&after);
            let kept = before
                .iter()
                .filter(|chunk| {
                    after_ranges
                        .iter()
                        .any(|range| &after[range.clone()] == **chunk)
                })
                .count();

            assert!(
                kept + 2 >= before.len(),
                "{width} {little_endian} {bom}: {kept} of {} kept",
                before.len()
            );
        }
    }

    #[test]
    fn a_text_chunker_cuts_at_the_ends_of_lines() {
        let content = lines(0, 2000);
        let ranges = Text::new(64, 256, 1024).split(&content);

        assert!(covers(&ranges, content.len()));
        // Every chunk but the last ends where a line ends, which is what makes each of them a
        // whole number of lines.
        for range in &ranges {
            if range.end < content.len() {
                assert_eq!(content[range.end - 1], b'\n', "{range:?}");
            }
            // A cut moved on to the next line end may overshoot `max` by the line it moved over,
            // and no line here is anywhere near this long.
            assert!(range.len() <= 1024 + 32, "{range:?}");
        }
    }

    #[test]
    fn a_text_chunker_stops_at_the_bound_inside_one_enormous_line() {
        // One line and nothing else: no line end tells the cut where it may stop, so the bound is the
        // only thing standing between this and the whole content as one chunk.
        let content = vec![b'x'; 100_000];
        let ranges = Text::new(64, 256, 1024).split(&content);

        assert!(covers(&ranges, content.len()));
        assert!(ranges.len() > 1, "{ranges:?}");
        for range in &ranges {
            assert!(range.len() <= 2 * 1024, "{range:?} among {ranges:?}");
        }
    }

    #[test]
    fn a_line_an_edit_did_not_touch_is_the_same_chunk() {
        let before = lines(0, 2000);

        // The same lines, with one added in the middle of them.
        let mut after = lines(0, 1000);
        after.extend_from_slice(b"a line that was added\n");
        after.extend_from_slice(&lines(1000, 2000));

        let chunks = |content: &[u8]| -> Vec<Vec<u8>> {
            Text::new(64, 256, 1024)
                .split(content)
                .iter()
                .map(|range| content[range.clone()].to_vec())
                .collect()
        };
        let before = chunks(&before);
        let after = chunks(&after);

        let shared = before.iter().filter(|chunk| after.contains(chunk)).count();

        // Lines are what an edit moves, so only the lines it landed between come out new.
        assert!(shared + 2 >= before.len(), "{shared} of {}", before.len());
    }

    #[test]
    fn every_chunking_cut_covers_the_content() {
        let content = b"the same bytes, cut four ways";

        for chunking in [
            Chunking::Whole,
            Chunking::Fixed { size: 5 },
            Chunking::Cdc {
                min: 4,
                average: 8,
                max: 16,
            },
            Chunking::Text {
                min: 4,
                average: 8,
                max: 16,
            },
            Chunking::Zip,
            // A name that names no policy of this build: still a cut, and still one that covers
            // what it was given, which is what lets `split` stay a total function.
            Chunking::Policy("no-policy-is-called-this"),
        ] {
            assert!(
                covers(&chunking.split(content), content.len()),
                "{chunking:?}"
            );
        }
    }

    #[test]
    fn a_name_that_names_nothing_is_cut_whole() {
        // `split` answers with ranges and cannot fail, so a policy this build does not carry is the
        // one answer it can give that is always right. Nothing chooses a policy this way: the paths
        // that do resolve the name first and refuse it where there is somewhere to report it.
        assert_eq!(
            Chunking::Policy("no-policy-is-called-this").split(b"abc"),
            Chunking::Whole.split(b"abc")
        );
    }

    #[test]
    fn an_empty_content_is_cut_into_nothing() {
        assert_eq!(Chunking::Fixed { size: 4 }.split(b""), Vec::new());
        assert_eq!(
            Chunking::Cdc {
                min: 4,
                average: 8,
                max: 16,
            }
            .split(b""),
            Vec::new()
        );
    }
}
