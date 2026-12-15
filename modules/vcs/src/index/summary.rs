//! What an index holds, set by set, so two ends can tell what differs before anything moves.
//!
//! An index sync used to exchange every key either side held, even when the two indexes already
//! agreed. A summary answers the same questions with digests: one for all the keys the index holds
//! once, one for its loose keys, and one for each pack's keys.
//!
//! The digest of a set is taken over its keys in key order and names no set kind or pack number, so
//! two ends that hold one key set in different places still recognise it: a loose set here and a
//! pack there whose keys match share one digest. That is what lets a sync carry only the sets whose
//! digests the other side does not name, rather than every set whose storage happens to differ.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use rorolala_storage::{Blake3Hash, PackEntry, PackIndex};

use crate::error::VCSIndexError;
use crate::{Hash, VCSIndex};

/// The magic bytes that open an encoded summary.
const SUMMARY_MAGIC: &[u8; 4] = b"RLIS";

/// The format version this build writes and reads.
const SUMMARY_VERSION: u8 = 1;

/// How many bytes one key digest takes.
const DIGEST_LEN: usize = 32;

/// How many bytes the pack count takes.
const COUNT_LEN: usize = size_of::<u64>();

/// The domain every key-set digest is taken under.
///
/// The loose set and a pack's set share one domain because they are one kind of thing: a set of
/// keys that crosses as a unit. Two ends holding the same set in different places must reach the
/// same digest for it.
const SET_DOMAIN: &[u8] = b"rorolala.vcs.index.set.v1";

/// The domain the digest of every key the index holds once is taken under.
const ALL_DOMAIN: &[u8] = b"rorolala.vcs.index.all.v1";

/// How many bytes one pack record takes: its number and the digest of its keys.
const PACK_RECORD_LEN: usize = size_of::<u64>() + DIGEST_LEN;

/// How many bytes come before the first pack record.
const HEADER_LEN: usize = SUMMARY_MAGIC.len() + size_of::<u8>() + 2 * DIGEST_LEN + COUNT_LEN;

/// What one index holds, set by set, as two ends compare before moving anything.
///
/// `matches` compares what both indexes hold as one set of keys, whatever sets hold them: a
/// Workspace whose keys are still loose and a Vault that received them into a pack hold the same
/// keys, and a sync between them has nothing to carry. The set digests are what a sync reads when
/// the two hold different keys: a set whose digest the other side names is already there, and every
/// other set is what its side offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VCSIndexSummary {
    /// The digest of every key the index holds once, whether loose or packed.
    all: Blake3Hash,
    /// The digest of the loose key set.
    loose: Blake3Hash,
    /// The digest of each non-empty pack's key set, by pack number.
    packs: BTreeMap<u64, Blake3Hash>,
}

impl VCSIndexSummary {
    /// The bytes a summary crosses as.
    ///
    /// The encoding is versioned and self-sizing: a summary a later build reads is refused rather
    /// than misread when the shape it names is not one this build writes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_LEN + self.packs.len() * PACK_RECORD_LEN);
        bytes.extend_from_slice(SUMMARY_MAGIC);
        bytes.push(SUMMARY_VERSION);
        bytes.extend_from_slice(&self.all);
        bytes.extend_from_slice(&self.loose);
        bytes.extend_from_slice(
            &u64::try_from(self.packs.len())
                .unwrap_or(u64::MAX)
                .to_be_bytes(),
        );

        for (pack, digest) in &self.packs {
            bytes.extend_from_slice(&pack.to_be_bytes());
            bytes.extend_from_slice(digest);
        }

        bytes
    }

    /// Reads a summary written by [`encode`](Self::encode).
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::Malformed`] when `bytes` is not a summary this build writes, a
    /// pack number is repeated or out of order, or bytes are left over.
    pub fn decode(bytes: &[u8]) -> Result<Self, VCSIndexError> {
        if bytes.len() < HEADER_LEN {
            return Err(VCSIndexError::Malformed);
        }

        let rest = bytes
            .strip_prefix(SUMMARY_MAGIC)
            .ok_or(VCSIndexError::Malformed)?;
        let (version, rest) = rest.split_first().ok_or(VCSIndexError::Malformed)?;
        if *version != SUMMARY_VERSION {
            return Err(VCSIndexError::Malformed);
        }

        let (all, rest) = split_digest(rest)?;
        let (loose, rest) = split_digest(rest)?;
        let (count, mut rest) = rest
            .split_at_checked(COUNT_LEN)
            .ok_or(VCSIndexError::Malformed)?;
        let count: [u8; COUNT_LEN] = count.try_into().map_err(|_| VCSIndexError::Malformed)?;
        let count =
            usize::try_from(u64::from_be_bytes(count)).map_err(|_| VCSIndexError::Malformed)?;

        // A count the bytes cannot back is not one a summary of this size can mean, and reserving
        // room for it would be reserving room a corrupt count asked for.
        if count > rest.len() / PACK_RECORD_LEN {
            return Err(VCSIndexError::Malformed);
        }

        let mut packs = BTreeMap::new();
        for _ in 0..count {
            let (pack, after) = rest
                .split_at_checked(size_of::<u64>())
                .ok_or(VCSIndexError::Malformed)?;
            let pack: [u8; size_of::<u64>()] =
                pack.try_into().map_err(|_| VCSIndexError::Malformed)?;
            let pack = u64::from_be_bytes(pack);
            let (digest, after) = split_digest(after)?;

            // Pack numbers are written in order and once each, so a summary that repeats or
            // reorders one is not one this build wrote.
            if packs.keys().next_back().is_some_and(|last| *last >= pack) {
                return Err(VCSIndexError::Malformed);
            }
            packs.insert(pack, digest);
            rest = after;
        }

        if !rest.is_empty() {
            return Err(VCSIndexError::Malformed);
        }

        Ok(Self { all, loose, packs })
    }

    /// Whether both summaries name the same keys, whichever sets hold them.
    ///
    /// A sync that finds this true has nothing to carry: each index already holds what the other
    /// does, even if one keeps its keys loose and the other packed.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        self.all == other.all
    }

    /// The digest of the loose key set.
    #[must_use]
    pub const fn loose_digest(&self) -> &Blake3Hash {
        &self.loose
    }

    /// The digest of each non-empty pack's key set, by pack number.
    #[must_use]
    pub const fn pack_digests(&self) -> &BTreeMap<u64, Blake3Hash> {
        &self.packs
    }

    /// Whether this summary names `digest` as one of its key sets, loose or packed.
    ///
    /// The empty set is named by every index: it holds no keys anywhere, so a side with nothing
    /// loose and a side with nothing loose have the same loose keys, and neither offers the other
    /// anything for it.
    fn names(&self, digest: &Blake3Hash) -> bool {
        digest == empty_set_digest()
            || self.loose == *digest
            || self.packs.values().any(|held| held == digest)
    }

    /// The packs `peer` names whose key sets this summary does not name, lowest first.
    ///
    /// A pack here is one the local index lacks or holds under a key set unlike the peer's, so it
    /// names keys a sync may have to bring over.
    #[must_use]
    pub fn missing_packs(&self, peer: &Self) -> Vec<u64> {
        peer.packs
            .iter()
            .filter(|(_, digest)| !self.names(digest))
            .map(|(pack, _)| *pack)
            .collect()
    }

    /// Whether the loose key set `peer` names is one this summary does not name.
    #[must_use]
    pub fn missing_loose(&self, peer: &Self) -> bool {
        !self.names(&peer.loose)
    }

    /// The packs this summary names whose key sets `peer` does not name, lowest first.
    ///
    /// These are the packs whose keys the peer lacks or holds differently: the sets this side
    /// offers to it.
    #[must_use]
    pub fn surplus_packs(&self, peer: &Self) -> Vec<u64> {
        self.packs
            .iter()
            .filter(|(_, digest)| !peer.names(digest))
            .map(|(pack, _)| *pack)
            .collect()
    }

    /// Whether this summary's loose key set is one `peer` does not name.
    #[must_use]
    pub fn surplus_loose(&self, peer: &Self) -> bool {
        !peer.names(&self.loose)
    }

    /// The packs this summary names whose key sets `peer` names too, lowest first.
    ///
    /// These sets hold the same keys on both ends, so they are the shared part a sync subtracts
    /// from what either side offers.
    #[must_use]
    pub fn matched_packs(&self, peer: &Self) -> Vec<u64> {
        self.packs
            .iter()
            .filter(|(_, digest)| peer.names(digest))
            .map(|(pack, _)| *pack)
            .collect()
    }

    /// Whether this summary's loose key set is one `peer` names.
    #[must_use]
    pub fn matched_loose(&self, peer: &Self) -> bool {
        peer.names(&self.loose)
    }
}

impl VCSIndex {
    /// The digest of every key this index holds once, of its loose key set, and of each non-empty
    /// pack's key set.
    ///
    /// This is what a sync compares before exchanging keys: two indexes whose summaries match hold
    /// the same keys, so there is nothing to carry. Reading it costs one listing of the loose keys
    /// and one pass over each pack's index, not a read of any object.
    ///
    /// A pack whose index cannot be read is left out, the same way
    /// [`object_keys`](Self::object_keys) leaves out what a broken index names;
    /// [`broken_packs`](Self::broken_packs) reports it.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::Io`] when the loose tree or a pack index cannot be read.
    pub async fn summary(&self) -> Result<VCSIndexSummary, VCSIndexError> {
        let loose = self.list_loose_keys().await?;
        let loose_digest = hash_keys(SET_DOMAIN, loose.len(), loose.iter().copied());
        let mut all_keys = loose;

        let mut packs = BTreeMap::new();
        for index in self.packs().await? {
            let Some(directory) = self.readable_pack_index(index).await? else {
                continue;
            };
            if directory.is_empty() {
                continue;
            }

            let digest = hash_keys(
                SET_DOMAIN,
                directory.len(),
                directory.entries().iter().map(PackEntry::key),
            );
            packs.insert(index, digest);
            all_keys.extend(directory.entries().iter().map(PackEntry::key));
        }

        // Every key once, in the one order both ends reach, so two indexes that hold the same keys
        // apart from where they sit compare equal.
        all_keys.sort_unstable();
        all_keys.dedup();
        let all = hash_keys(ALL_DOMAIN, all_keys.len(), all_keys.into_iter());

        Ok(VCSIndexSummary {
            all,
            loose: loose_digest,
            packs,
        })
    }

    /// The keys this index holds in the sets `packs` names and, when `loose` is set, in its loose
    /// set, in key order and without a key twice.
    ///
    /// A sync reads the sets its own summary says the peer does not name to offer them, and the
    /// sets both summaries name as the shared part; the two selections are disjoint by set, so one
    /// pass over the index answers both. A pack a summary named that has gone since is skipped,
    /// which is the same answer as a pack whose index cannot be read.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::Io`] when the loose tree or a pack index cannot be read.
    pub async fn keys_of_sets(
        &self,
        packs: &[u64],
        loose: bool,
    ) -> Result<Vec<Hash>, VCSIndexError> {
        let mut keys = BTreeSet::new();

        if loose {
            keys.extend(self.list_loose_keys().await?);
        }

        for &index in packs {
            let Some(directory) = self.readable_pack_index(index).await? else {
                continue;
            };
            keys.extend(directory.entries().iter().map(PackEntry::key));
        }

        Ok(keys.into_iter().collect())
    }

    /// The index of pack `index` when it reads, or nothing when it is gone or broken.
    ///
    /// A pack index that does not decode is passed over the way a listing passes over it: one
    /// index gone wrong must not hide what the other packs hold, and
    /// [`broken_packs`](Self::broken_packs) names it.
    async fn readable_pack_index(
        &self,
        index: u64,
    ) -> Result<Option<Arc<PackIndex>>, VCSIndexError> {
        match self.read_pack_index(index).await {
            Ok(Some(directory)) => Ok(Some(directory)),
            Ok(None) | Err(VCSIndexError::Malformed) => Ok(None),
            Err(VCSIndexError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

/// The digest of the empty key set, which every index names.
fn empty_set_digest() -> &'static Blake3Hash {
    static EMPTY: OnceLock<Blake3Hash> = OnceLock::new();

    EMPTY.get_or_init(|| hash_keys(SET_DOMAIN, 0, std::iter::empty()))
}

/// The digest of a key set, taken over its keys in key order under the set domain.
///
/// This is the digest [`VCSIndexSummary`] takes of a loose or packed set. A sync that reads a
/// shared set on each side compares these digests before carrying anything, so two sides whose
/// reads drifted apart fail cleanly instead of deriving different directions.
#[must_use]
pub fn key_set_digest(keys: &[Hash]) -> Blake3Hash {
    hash_keys(SET_DOMAIN, keys.len(), keys.iter().copied())
}

/// The digest of `count` keys under `domain`, taken over them in key order.
fn hash_keys(domain: &[u8], count: usize, keys: impl Iterator<Item = Hash>) -> Blake3Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&u64::try_from(count).unwrap_or(u64::MAX).to_be_bytes());
    for key in keys {
        hasher.update(key.digest());
    }

    hasher.finalize().into()
}

/// One digest off the front of `bytes`, and what follows it.
fn split_digest(bytes: &[u8]) -> Result<(Blake3Hash, &[u8]), VCSIndexError> {
    let (digest, rest) = bytes
        .split_at_checked(DIGEST_LEN)
        .ok_or(VCSIndexError::Malformed)?;
    let digest: Blake3Hash = digest.try_into().map_err(|_| VCSIndexError::Malformed)?;

    Ok((digest, rest))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_utils_location::Locate as _;

    use super::{VCSIndex, VCSIndexSummary, key_set_digest};
    use crate::Version;

    /// A directory of its own, emptied before a rerun.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-vcs-summary-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// Writes `seed` as a version object into `index` and answers the key it took.
    fn version(index: &VCSIndex, seed: u8) -> crate::Hash {
        run(index.write(Version::new_bare_version([seed; 32], 0))).expect("a version is written")
    }

    /// Writes `seeds` as one pack in `index`, and answers their keys.
    fn packed(index: &VCSIndex, seeds: &[u8]) -> Vec<crate::Hash> {
        let mut batch = index.batch();
        let keys: Vec<crate::Hash> = seeds
            .iter()
            .map(|seed| batch.add(&Version::new_bare_version([*seed; 32], 0)))
            .collect();
        run(batch.publish()).expect("the batch publishes");

        keys
    }

    /// Two indexes holding the same loose keys summarise alike, whatever order the keys were
    /// written in; one extra key is one the other does not match.
    #[test]
    fn two_indexes_holding_the_same_keys_compare_equal() {
        let left = VCSIndex::create(scratch("equal-left"));
        let right = VCSIndex::create(scratch("equal-right"));
        version(&left, 1);
        version(&left, 2);
        version(&right, 2);
        version(&right, 1);

        let left_summary = run(left.summary()).unwrap();
        let right_summary = run(right.summary()).unwrap();

        assert!(left_summary.matches(&right_summary));
        assert_eq!(
            left_summary.missing_packs(&right_summary),
            Vec::<u64>::new()
        );
        assert!(!left_summary.missing_loose(&right_summary));
        assert!(!left_summary.surplus_loose(&right_summary));
        assert_eq!(
            left_summary.surplus_packs(&right_summary),
            Vec::<u64>::new()
        );
        assert_eq!(
            left_summary.matched_packs(&right_summary),
            Vec::<u64>::new()
        );
        assert!(left_summary.matched_loose(&right_summary));

        version(&right, 3);
        let changed = run(right.summary()).unwrap();

        assert!(!left_summary.matches(&changed));
        assert!(left_summary.missing_loose(&changed));
        assert!(left_summary.surplus_loose(&changed));
        assert_eq!(left_summary.missing_packs(&changed), Vec::<u64>::new());
        assert_eq!(left_summary.surplus_packs(&changed), Vec::<u64>::new());

        let _ = fs::remove_dir_all(left.get_root());
        let _ = fs::remove_dir_all(right.get_root());
    }

    /// One key set kept loose on one side and in a pack on the other is the same set: the summaries
    /// match, and each side names the set the other has.
    #[test]
    fn one_key_set_loose_and_packed_is_recognised_as_the_same() {
        let loose = VCSIndex::create(scratch("loose-side"));
        let packed_side = VCSIndex::create(scratch("packed-side"));
        version(&loose, 11);
        version(&loose, 12);
        packed(&packed_side, &[11, 12]);

        let loose_summary = run(loose.summary()).unwrap();
        let packed_summary = run(packed_side.summary()).unwrap();

        assert!(loose_summary.matches(&packed_summary));
        let mut keys = run(loose.object_keys()).unwrap();
        keys.sort_unstable();
        assert_eq!(key_set_digest(&keys), *loose_summary.loose_digest());
        assert_eq!(
            key_set_digest(&keys),
            *packed_summary.pack_digests().get(&0).unwrap()
        );
        assert_eq!(
            loose_summary.loose_digest(),
            packed_summary.pack_digests().get(&0).unwrap()
        );
        assert_eq!(
            loose_summary.missing_packs(&packed_summary),
            Vec::<u64>::new()
        );
        assert!(loose_summary.matched_loose(&packed_summary));
        assert!(!loose_summary.surplus_loose(&packed_summary));
        assert_eq!(
            loose_summary.surplus_packs(&packed_summary),
            Vec::<u64>::new()
        );

        assert_eq!(packed_summary.matched_packs(&loose_summary), vec![0]);
        assert!(!packed_summary.missing_loose(&loose_summary));
        assert!(!packed_summary.surplus_loose(&loose_summary));
        assert!(packed_summary.matched_loose(&loose_summary));

        let _ = fs::remove_dir_all(loose.get_root());
        let _ = fs::remove_dir_all(packed_side.get_root());
    }

    /// A summary crosses as its bytes and comes back as it went out; bytes that are not one this
    /// build writes are refused rather than read as something else.
    #[test]
    fn a_summary_round_trips_through_its_bytes() {
        let index = VCSIndex::create(scratch("round-trip"));
        version(&index, 1);
        packed(&index, &[2, 3]);
        let summary = run(index.summary()).unwrap();

        let bytes = summary.encode();
        assert_eq!(VCSIndexSummary::decode(&bytes).unwrap(), summary);

        // The magic says what the bytes are.
        let mut wrong_magic = bytes.clone();
        wrong_magic[0] = b'X';
        assert!(VCSIndexSummary::decode(&wrong_magic).is_err());

        // The version says which shape they are.
        let mut wrong_version = bytes.clone();
        wrong_version[4] = 2;
        assert!(VCSIndexSummary::decode(&wrong_version).is_err());

        // A count larger than the records can back is refused.
        let mut bad_count = bytes.clone();
        let count_at = 4 + 1 + 2 * 32;
        bad_count[count_at + 7] = 2;
        assert!(VCSIndexSummary::decode(&bad_count).is_err());

        // Bytes after the records are not part of a summary.
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(VCSIndexSummary::decode(&extra).is_err());

        // A summary cut short does not read.
        assert!(VCSIndexSummary::decode(&bytes[..bytes.len().saturating_sub(1)]).is_err());
        assert!(VCSIndexSummary::decode(&[]).is_err());

        let _ = fs::remove_dir_all(index.get_root());
    }

    /// A pack only one side holds is a pack the other side is missing, and the sets both name are
    /// the matched ones.
    #[test]
    fn the_missing_and_matched_sets_are_read_off_the_summaries() {
        let both = VCSIndex::create(scratch("both"));
        version(&both, 21);
        packed(&both, &[22, 23]);
        let two_packs = VCSIndex::create(scratch("two-packs"));
        version(&two_packs, 21);
        packed(&two_packs, &[22, 23]);
        packed(&two_packs, &[24]);

        let both_summary = run(both.summary()).unwrap();
        let two_packs_summary = run(two_packs.summary()).unwrap();

        assert_eq!(both_summary.matched_packs(&two_packs_summary), vec![0]);
        assert_eq!(both_summary.missing_packs(&two_packs_summary), vec![1]);
        assert_eq!(two_packs_summary.surplus_packs(&both_summary), vec![1]);
        assert!(both_summary.matched_loose(&two_packs_summary));

        let _ = fs::remove_dir_all(both.get_root());
        let _ = fs::remove_dir_all(two_packs.get_root());
    }

    /// A selection reads only the sets it names, and a key kept both loose and packed is read once.
    #[test]
    fn a_key_selection_reads_the_sets_it_names() {
        let index = VCSIndex::create(scratch("selection"));
        let one = version(&index, 31);
        let two = version(&index, 32);
        // Pack the two keys and leave the loose files beside the pack, so one key is in both places.
        packed(&index, &[31, 32]);

        assert_eq!(
            run(index.keys_of_sets(&[0], false)).unwrap(),
            vec![one, two]
        );
        assert_eq!(run(index.keys_of_sets(&[], true)).unwrap(), vec![one, two]);
        assert_eq!(run(index.keys_of_sets(&[0], true)).unwrap(), vec![one, two]);
        assert_eq!(run(index.keys_of_sets(&[], false)).unwrap(), Vec::new());
        assert_eq!(run(index.keys_of_sets(&[7], true)).unwrap(), vec![one, two]);

        let _ = fs::remove_dir_all(index.get_root());
    }
}
