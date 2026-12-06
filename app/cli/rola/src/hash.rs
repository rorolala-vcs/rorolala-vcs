//! Naming a hash by the head of it.
//!
//! A digest is long enough that a person reads and writes only its head, so a command that takes a
//! hash reads either the whole thing or enough of the front that only one object the run can reach
//! starts with it. Which objects those are is the command's own question, a `vcs-index` write
//! names a version where a `storage` read names a key, so the candidates are handed in.
//!
//! A whole hash is read on its own and never looked up: a command that takes a hash it need not
//! have, `vcs-index write-variant` records one it never checked, must go on taking it. Only a
//! head is resolved, and only against what the run can list.

use std::str::FromStr as _;

use librorolala::storage::{Key, Resolved, ShortHash};
use rust_i18n::t;
use uuid::Uuid;

/// The number of hexadecimal characters a hash is shown by.
pub const HASH_HEAD: usize = 7;

/// The number of hexadecimal characters a `Uuid` is shown by.
pub const UUID_HEAD: usize = 8;

/// The head of `hash`, as a table or a list shows it.
#[must_use]
pub fn hash_head(hash: &str) -> &str {
    &hash[..hash.len().min(HASH_HEAD)]
}

/// The head of `uuid`, as a table or a list shows it.
#[must_use]
pub fn uuid_head(uuid: &str) -> &str {
    &uuid[..uuid.len().min(UUID_HEAD)]
}

/// Whether `text` is shaped like the head of a `Uuid` rather than a name or a path.
#[must_use]
pub fn looks_like_uuid_head(text: &str) -> bool {
    (UUID_HEAD..=32).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Why a word named no one `Uuid`.
#[derive(Debug)]
pub enum UuidMiss {
    /// It reads as neither a `Uuid` nor the head of one.
    Malformed,
    /// It reads as a head, and nothing the run can reach starts with it.
    Unknown,
    /// It reads as a head, and more than one entry starts with it.
    Ambiguous(Vec<String>),
}

impl UuidMiss {
    /// The reason, drawn the area's own way for a malformed word and the shared way otherwise.
    pub fn reason(&self, uuid: &str, malformed: impl FnOnce() -> String) -> String {
        match self {
            Self::Malformed => malformed(),
            Self::Unknown => t!("common.err_uuid_unknown", uuid = uuid)
                .trim()
                .to_string(),
            Self::Ambiguous(candidates) => t!(
                "common.err_uuid_ambiguous",
                uuid = uuid,
                candidates = candidates.join(", ")
            )
            .trim()
            .to_string(),
        }
    }

    /// The help line, which says what to do about it.
    pub fn help(&self, malformed: &str) -> String {
        match self {
            Self::Malformed => malformed.to_owned(),
            Self::Unknown | Self::Ambiguous(_) => t!("common.err_uuid_help").trim().to_owned(),
        }
    }
}

/// Why a word named no one hash.
pub enum HashMiss {
    /// It reads as neither a hash nor the head of one.
    Malformed,
    /// It reads as a head, and nothing the run can reach starts with it.
    Unknown,
    /// It reads as a head, and more than one thing the run can reach starts with it.
    Ambiguous(Vec<String>),
}

impl HashMiss {
    /// The reason, drawn the area's own way for a malformed hash and the shared way otherwise.
    ///
    /// `malformed` is the area's own words: every command has said what a hash looks like, and a
    /// word that is not one still gets them.
    pub fn reason(&self, hash: &str, malformed: impl FnOnce() -> String) -> String {
        match self {
            Self::Malformed => malformed(),
            Self::Unknown => t!("common.err_hash_unknown", hash = hash)
                .trim()
                .to_string(),
            Self::Ambiguous(candidates) => t!(
                "common.err_hash_ambiguous",
                hash = hash,
                candidates = candidates.join(", ")
            )
            .trim()
            .to_string(),
        }
    }

    /// The help line, which says what to do about it.
    ///
    /// `malformed` is the area's own help for a word that is not a hash; a head that names nothing
    /// or several things is the same advice wherever it was typed, so it is said once.
    pub fn help(&self, malformed: &str) -> String {
        match self {
            Self::Malformed => malformed.to_owned(),
            Self::Unknown | Self::Ambiguous(_) => t!("common.err_hash_help").trim().to_owned(),
        }
    }
}

/// Whether `text` is shaped like a hash or the head of one, rather than like a name or a path.
///
/// A command that tells a hash from a Vault's name by shape asks this: a head is as much a hash as
/// a whole one, so a name of four hex digits is read as a hash, the price of naming a hash by its
/// head without a marker in front of it.
#[must_use]
pub fn looks_like_hash(text: &str) -> bool {
    Key::from_str(text).is_ok() || ShortHash::new(text).is_ok()
}

/// Reads `text` as a whole hash, or as the head of one among `candidates`.
///
/// The candidates are asked for only when `text` is a head: a whole hash is read on its own, so a
/// command that takes one pays no listing.
///
/// # Errors
///
/// [`HashMiss::Malformed`] when it reads as neither, [`HashMiss::Unknown`] when it reads as a head
/// nothing starts with, and [`HashMiss::Ambiguous`] when several things do.
pub fn resolve(text: &str, candidates: impl FnOnce() -> Vec<Key>) -> Result<Key, HashMiss> {
    if let Ok(key) = Key::from_str(text) {
        return Ok(key);
    }

    resolve_among(text, &candidates())
}

/// Reads `text` as `resolve` does, with the candidates already in hand.
///
/// It is [`resolve`] for a caller that has the listing already, a command resolving several words
/// against one listing lists once. A whole hash is still read on its own: resolving it against a
/// listing would refuse a hash the run does not hold, which a sync of one is allowed to name.
///
/// # Errors
///
/// As [`resolve`].
pub fn resolve_among(text: &str, candidates: &[Key]) -> Result<Key, HashMiss> {
    if let Ok(key) = Key::from_str(text) {
        return Ok(key);
    }

    let Ok(head) = ShortHash::new(text) else {
        return Err(HashMiss::Malformed);
    };

    match head.resolve(candidates.iter()) {
        Resolved::ExactlyOne(key) => Ok(key),
        Resolved::NoMatch => Err(HashMiss::Unknown),
        Resolved::Ambiguous(keys) => Err(HashMiss::Ambiguous(keys.iter().map(Key::hex).collect())),
    }
}

/// Reads `text` as a whole `Uuid`, or as the head of one among `candidates`.
///
/// # Errors
///
/// [`UuidMiss::Malformed`] when it reads as neither, [`UuidMiss::Unknown`] when it reads
/// as a head nothing starts with, and [`UuidMiss::Ambiguous`] when several entries do.
pub fn resolve_uuid(text: &str, candidates: impl FnOnce() -> Vec<Uuid>) -> Result<Uuid, UuidMiss> {
    let text = text.trim();

    if let Ok(id) = Uuid::parse_str(text) {
        return Ok(id);
    }

    resolve_uuid_among(text, &candidates())
}

/// Reads `text` as [`resolve_uuid`] does, with the candidates already in hand.
///
/// # Errors
///
/// As [`resolve_uuid`].
pub fn resolve_uuid_among(text: &str, candidates: &[Uuid]) -> Result<Uuid, UuidMiss> {
    let text = text.trim();

    if let Ok(id) = Uuid::parse_str(text) {
        return Ok(id);
    }

    if !looks_like_uuid_head(text) {
        return Err(UuidMiss::Malformed);
    }

    let head = text.to_ascii_lowercase();
    let mut named: Vec<Uuid> = Vec::new();

    for id in candidates {
        if id.simple().to_string().starts_with(&head) && !named.contains(id) {
            named.push(*id);
        }
    }

    match named.len() {
        0 => Err(UuidMiss::Unknown),
        1 => Ok(named[0]),
        _ => Err(UuidMiss::Ambiguous(
            named.iter().map(ToString::to_string).collect(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{
        HASH_HEAD, UUID_HEAD, UuidMiss, hash_head, looks_like_uuid_head, resolve_uuid,
        resolve_uuid_among, uuid_head,
    };

    const ALPHA: Uuid = Uuid::from_u128(0x3f2a_9c1e_0000_0000_0000_0000_0000_0001);
    const BETA: Uuid = Uuid::from_u128(0x9b4e_7d02_0000_0000_0000_0000_0000_0002);

    #[test]
    fn a_hash_is_shown_by_its_first_seven_digits() {
        let hash = "0123456789abcdef".repeat(4);

        assert_eq!(hash_head(&hash), &hash[..HASH_HEAD]);
        assert_eq!(hash_head("abc"), "abc");
    }

    #[test]
    fn a_uuid_is_shown_by_its_first_eight_digits() {
        let text = ALPHA.to_string();

        assert_eq!(uuid_head(&text), &text[..UUID_HEAD]);
        assert_eq!(uuid_head("3f2a9c1e"), "3f2a9c1e");
    }

    #[test]
    fn a_uuid_head_is_eight_to_thirty_two_hex_digits() {
        assert!(looks_like_uuid_head("3f2a9c1e"));
        assert!(looks_like_uuid_head(&ALPHA.simple().to_string()));
        assert!(!looks_like_uuid_head("3f2a9c1"));
        assert!(!looks_like_uuid_head(&ALPHA.to_string()));
        assert!(!looks_like_uuid_head("not-a-uuid"));
    }

    #[test]
    fn a_whole_uuid_is_read_without_candidates() {
        assert_eq!(
            resolve_uuid(&ALPHA.to_string(), Vec::new).expect("the whole uuid reads"),
            ALPHA
        );
    }

    #[test]
    fn a_uuid_head_is_resolved_among_the_candidates() {
        let head = &ALPHA.to_string()[..UUID_HEAD];

        assert_eq!(
            resolve_uuid(head, || vec![ALPHA, BETA]).expect("the head names one uuid"),
            ALPHA
        );
    }

    #[test]
    fn a_uuid_head_that_names_nothing_is_unknown() {
        let head = &BETA.to_string()[..UUID_HEAD];

        assert!(matches!(
            resolve_uuid(head, || vec![ALPHA]),
            Err(UuidMiss::Unknown)
        ));
    }

    #[test]
    fn a_uuid_head_that_names_two_is_ambiguous() {
        let head = &ALPHA.to_string()[..UUID_HEAD];
        let same_head = Uuid::from_u128(0x3f2a_9c1e_0000_0000_0000_0000_0000_0002);

        if let Err(UuidMiss::Ambiguous(candidates)) = resolve_uuid_among(head, &[ALPHA, same_head])
        {
            assert_eq!(candidates.len(), 2);
        } else {
            panic!("the head should name two uuids");
        }
    }

    #[test]
    fn a_word_that_is_no_uuid_and_no_head_is_malformed() {
        assert!(matches!(
            resolve_uuid("not-a-uuid", Vec::new),
            Err(UuidMiss::Malformed)
        ));
    }
}
