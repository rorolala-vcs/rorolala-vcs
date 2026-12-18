//! How a store decides what to do with the content it is handed.
//!
//! This is the one place a store looks at content and chooses: whether what is in front of it is worth
//! compressing, and whether it is cut and how. Nothing about the answer is written down except the
//! result of it, so the same content may be written differently on another day without any key
//! changing.
//!
//! The choice is made from the content alone (from samples of its opening, middle and end, and how
//! long it is) so a write from a file and a write from a transfer land the same way, and neither has
//! to be told what it is being given.

use std::fs;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use super::RorolalaStorage;
use super::consts::{
    BINARY_CUT, BINARY_CUT_FROM, HIGH_ENTROPY_BITS, LARGE_CUT, LARGE_CUT_FROM, MEDIUM_CUT,
    MEDIUM_CUT_FROM, SNIFF_LEN, TEXT_CUT, TEXT_CUT_FROM, TEXT_PRINTABLE_PERCENT,
};
use crate::{AlgorithmChoice, Chunking, Codec, ZIP_MAGIC};

/// Up to three windows of a content: its opening, middle and closing bytes.
#[derive(Default)]
pub(super) struct Sample {
    head: Vec<u8>,
    middle: Vec<u8>,
    tail: Vec<u8>,
}

impl Sample {
    /// The opening window, which carries any format signature.
    fn head(&self) -> &[u8] {
        &self.head
    }

    /// Every non-empty window, in content order.
    fn windows(&self) -> impl Iterator<Item = &[u8]> {
        [
            self.head.as_slice(),
            self.middle.as_slice(),
            self.tail.as_slice(),
        ]
        .into_iter()
        .filter(|window| !window.is_empty())
    }
}

impl RorolalaStorage {
    /// Chooses how `file` is to be written.
    ///
    /// This is the choice made from a file: samples of its opening, middle and closing bytes are
    /// read, and how long it is is asked of the filesystem rather than of the content, nothing here
    /// reads the whole of a large file.
    ///
    /// The samples are read with a blocking `std` handle rather than through `tokio::fs`, which is
    /// what [`choose_algorithm`](crate::StorageBackend::choose_algorithm) is synchronous for: at most
    /// three windows of [`SNIFF_LEN`] bytes, in front of a write that reads the whole file. A caller
    /// on a task blocks it for about as long as that read takes, which is the same order as the
    /// metadata lookup beside it.
    pub(super) fn choose_for_file(&self, file: &Path) -> AlgorithmChoice {
        let size = fs::metadata(file).map_or(0, |data| data.len());
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        let sample = read_sample(file, size);

        // A container is claimed by its extension, and an extension is written by whoever saved the
        // file: `.MB` and `.mb` are one container to them, so they are one here. Lowercasing is one
        // small allocation in front of a write that reads the whole file.
        let extension = file
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase);

        self.choose_for(&sample, size, extension.as_deref())
    }

    /// Chooses how content held in memory is written, the way a transfer receives it.
    pub(super) fn choose_for_content(&self, content: &[u8]) -> AlgorithmChoice {
        let sample = sample_of(content);

        self.choose_for(&sample, content.len(), None)
    }

    /// Chooses how content is written, from a cut it was told, a container it claims, its sample and
    /// how long it is.
    ///
    /// The answers, in this order, and none of them needs to read the whole content to give one:
    ///
    /// - **A cut that was asked for** wins over every other answer: a store told which strategy a
    ///   write is to use is not being advised, so neither a claim nor a signature may overrule it.
    /// - **A container a policy claims by extension** is cut by the policy that claims it. The claim
    ///   is the one thing here that knows what the bytes are without reading them.
    /// - **A container a policy recognises by signature** is cut by that policy, so content arriving
    ///   without an extension is cut the same way its file would be.
    /// - **A packed container**, anything that starts with a ZIP's signature, which is what a `.zip`
    ///   and every format built on one are, is cut at the boundaries of what it packs. See
    ///   [`Chunking::Zip`]: boundaries given rather than searched for, and the cut that can tell what
    ///   is still the same bytes it is.
    /// - **Text** is cut at the ends of its lines once there is enough of it to be worth a manifest,
    ///   so that what a chunk holds is whole lines. See [`Text`]: lines are what an edit moves, so a
    ///   few of them changed costs those chunks rather than the file.
    /// - **High-entropy content**, already compressed or random-looking, uses a larger cut as the
    ///   file grows so the manifest, frame and index records stay a small share of the store.
    /// - **Other binary content** no claim and no signature took is cut where the content says so,
    ///   once there is enough of it for a manifest to pay for itself. See [`Cdc`]: a binary is edited
    ///   in place, so an edit then costs the chunks it fell in rather than the whole file.
    /// - **Anything else** is written as it came in, whole: it is too small for the manifest that
    ///   would say where the pieces are to pay for itself.
    ///
    /// The codec follows the same reading: text is compressed, ZIP and high-entropy content stay
    /// raw because compressing them gains nothing, and everything else uses the store's codec.
    ///
    /// What any answer comes to is not written down anywhere, so a store may be told to write
    /// differently tomorrow without a key changing.
    ///
    /// [`Cdc`]: crate::Chunking::Cdc
    /// [`Text`]: crate::Chunking::Text
    pub(super) fn choose_for(
        &self,
        sample: &Sample,
        size: usize,
        extension: Option<&str>,
    ) -> AlgorithmChoice {
        // The encoding and the cut are two decisions, taken apart from each other. What a caller
        // forces is a cut (a policy names how content is cut, not how it is stored) so forcing one
        // leaves the other where the content put it: text stays compressed and a container stays as
        // it came in.
        let container = starts_a_container(sample.head());
        let text = is_text(sample);
        let high_entropy = !container && !text && entropy(sample) >= HIGH_ENTROPY_BITS;
        let codec = if container || high_entropy {
            Codec::Raw
        } else if text {
            Codec::Zstd
        } else {
            self.codec
        };

        AlgorithmChoice::new(
            codec,
            self.choose_cut(sample, size, extension, container, text, high_entropy),
        )
    }

    /// Which cut, in the order this store decides it.
    fn choose_cut(
        &self,
        sample: &Sample,
        size: usize,
        extension: Option<&str>,
        container: bool,
        text: bool,
        high_entropy: bool,
    ) -> Chunking {
        if let Some(cut) = self.cut {
            return cut;
        }

        if let Some(extension) = extension
            && let Some(claimed) = crate::claiming(extension)
        {
            return Chunking::Policy(claimed.name);
        }

        if let Some(claimed) = crate::claiming_content(sample.head()) {
            return Chunking::Policy(claimed.name);
        }

        if container {
            return Chunking::Zip;
        }

        if text {
            return if size >= TEXT_CUT_FROM {
                TEXT_CUT
            } else {
                Chunking::Whole
            };
        }

        // What is left is content that does not read as text, so a cut on its content finds the
        // edits a save makes rather than the lines a person wrote. A binary below the threshold is
        // kept whole: a manifest for one or two chunks costs more than the deduplication it buys.
        if size >= BINARY_CUT_FROM {
            return if high_entropy {
                high_entropy_cut(size)
            } else {
                BINARY_CUT
            };
        }

        Chunking::Whole
    }
}

/// The cut high-entropy content of `size` bytes is written with.
const fn high_entropy_cut(size: usize) -> Chunking {
    if size >= LARGE_CUT_FROM {
        LARGE_CUT
    } else if size >= MEDIUM_CUT_FROM {
        MEDIUM_CUT
    } else {
        BINARY_CUT
    }
}

/// Whether `head`, the opening of some content, starts a signature this store recognises.
///
/// The only one it recognises is a ZIP's, which is what tells a packed container from content of any
/// other kind, see [`Zip`](crate::Zip) for what a container is taken apart by.
fn starts_a_container(head: &[u8]) -> bool {
    head.starts_with(&ZIP_MAGIC)
}

/// Whether `sample` reads as text.
///
/// A byte-order mark or a fixed-width ASCII layout says the content is UTF-16 or UTF-32 text even
/// though it contains zero bytes. Otherwise a zero byte says content is not text, and the printable
/// share keeps binary without a zero byte from being read as text.
fn is_text(sample: &Sample) -> bool {
    if sample.windows().next().is_none() {
        return true;
    }

    let head = sample.head();
    if wide_text(head) {
        return true;
    }
    if sample.windows().any(|window| window.contains(&0)) {
        return false;
    }

    let mut total = 0_usize;
    let mut printable = 0_usize;
    for window in sample.windows() {
        total += window.len();
        printable += window.iter().filter(|&&byte| printable_byte(byte)).count();
    }

    total > 0 && printable * 100 >= total * TEXT_PRINTABLE_PERCENT
}

/// Whether the opening bytes say the content is a wide text encoding.
fn wide_text(head: &[u8]) -> bool {
    if head.starts_with(&[0xEF, 0xBB, 0xBF])
        || head.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || head.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
        || head.starts_with(&[0xFF, 0xFE])
        || head.starts_with(&[0xFE, 0xFF])
    {
        return true;
    }

    patterned(head, 4, true)
        || patterned(head, 4, false)
        || patterned(head, 2, true)
        || patterned(head, 2, false)
}

/// Whether `sample` reads as fixed-width ASCII text with zero bytes in the expected positions.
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

        if zeros.iter().all(|byte| *byte == 0) && printable_byte(*value) {
            text_units += 1;
        }
    }

    text_units * 5 >= units * 4
}

/// Whether `byte` is one a text in ASCII range carries, newline and tab included.
const fn printable_byte(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r' || byte == b'\t' || (byte >= 0x20 && byte <= 0x7E)
}

/// The Shannon entropy of the sampled bytes, in bits per byte.
fn entropy(sample: &Sample) -> f64 {
    let mut counts = [0_u32; 256];
    let mut total = 0_u32;
    for window in sample.windows() {
        for &byte in window {
            counts[usize::from(byte)] += 1;
            total += 1;
        }
    }
    if total == 0 {
        return 0.0;
    }

    let total = f64::from(total);
    counts
        .iter()
        .filter(|&&count| count > 0)
        .map(|&count| {
            let share = f64::from(count) / total;
            -share * share.log2()
        })
        .sum()
}

/// Where the windows of a content `size` bytes long sit.
fn sample_offsets(size: usize) -> Vec<(usize, usize)> {
    if size <= 3 * SNIFF_LEN {
        return vec![(0, size)];
    }

    vec![
        (0, SNIFF_LEN),
        ((size - SNIFF_LEN) / 2, SNIFF_LEN),
        (size - SNIFF_LEN, SNIFF_LEN),
    ]
}

/// The windows of `content`, taken from the same offsets a file read uses.
pub(super) fn sample_of(content: &[u8]) -> Sample {
    let mut offsets = sample_offsets(content.len()).into_iter();
    let window = |range: Option<(usize, usize)>| {
        range.map_or_else(Vec::new, |(offset, len)| {
            let end = offset.saturating_add(len).min(content.len());
            content
                .get(offset..end)
                .map_or_else(Vec::new, <[u8]>::to_vec)
        })
    };

    Sample {
        head: window(offsets.next()),
        middle: window(offsets.next()),
        tail: window(offsets.next()),
    }
}

/// The windows of `file`, read with one blocking handle.
fn read_sample(file: &Path, size: usize) -> Sample {
    let Ok(mut handle) = fs::File::open(file) else {
        return Sample::default();
    };

    let mut offsets = sample_offsets(size).into_iter();
    let mut window = |range: Option<(usize, usize)>| {
        range.map_or_else(Vec::new, |(offset, len)| {
            read_window(&mut handle, offset, len)
        })
    };

    Sample {
        head: window(offsets.next()),
        middle: window(offsets.next()),
        tail: window(offsets.next()),
    }
}

/// Reads what is at `offset`, up to `len` bytes, from `handle`.
fn read_window(handle: &mut fs::File, offset: usize, len: usize) -> Vec<u8> {
    let Ok(offset) = u64::try_from(offset) else {
        return Vec::new();
    };
    if handle.seek(SeekFrom::Start(offset)).is_err() {
        return Vec::new();
    }

    let mut buffer = vec![0_u8; len];
    let mut filled = 0;
    while filled < buffer.len() {
        match handle.read(&mut buffer[filled..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => filled += read,
        }
    }
    buffer.truncate(filled);

    buffer
}
