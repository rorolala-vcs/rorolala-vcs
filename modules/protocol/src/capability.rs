//! What the two ends of a connection settle on before an action runs.
//!
//! A build answers a fixed set of actions, and a later build answers more than an earlier one
//! without changing the actions the earlier one had. Two ends therefore have to find the
//! newest action both of them answer to before either can ask for one, or a caller would name
//! an action the other end has never heard of and learn that only after the request.
//!
//! [`Supported`] is one end's whole answer: the protocol version it speaks and, for each API,
//! the versions it can run. [`select`] is the meeting point, and it is pure and symmetric, so
//! both ends compute the same [`Chosen`] from the same two tables without a second exchange to
//! agree on the first.

use std::collections::BTreeMap;

use rorolala_utils_lazyffi::lazyffi;
use serde::{Deserialize, Serialize};

use crate::ActionError;

/// The version of the protocol this build speaks.
///
/// It bounds which API versions can be chosen: an action version is a promise about the shapes
/// the API exchanges, so a version above the protocol both ends settled on is not something
/// either of them promised to hold.
pub const PROTOCOL_VERSION: u16 = 1;

/// What one end of a connection can run.
///
/// The table is built from the same action declarations that lay the registry out, so it says
/// what the build answers to rather than what someone wrote down beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[lazyffi(export = RolaSupported)]
pub struct Supported {
    /// The highest protocol version this end speaks.
    pub protocol: u16,
    /// Every API this end can run, and the versions of it it knows, highest first.
    pub apis: BTreeMap<String, Vec<u16>>,
}

impl Supported {
    /// Builds a table from rows of `(API, version, id)`, as the action declarations spell them.
    ///
    /// The id is not part of what is agreed: two ends that agree on an API and a version are
    /// agreeing on behavior, and which id reaches it is each end's own business. That is what
    /// lets one end move an action to a new id without the other end having to know.
    #[must_use]
    pub fn from_rows(rows: &[(&str, u16, u16)]) -> Self {
        let mut apis: BTreeMap<String, Vec<u16>> = BTreeMap::new();
        for (api, version, _) in rows {
            apis.entry((*api).to_owned()).or_default().push(*version);
        }

        for versions in apis.values_mut() {
            // Highest first, so a reader of the table sees the version a caller would want
            // first, and a repeated row cannot make one version look like two.
            versions.sort_unstable_by(|left, right| right.cmp(left));
            versions.dedup();
        }

        Self {
            protocol: PROTOCOL_VERSION,
            apis,
        }
    }
}

/// What both ends of a connection can run, once they have settled it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[lazyffi(export = RolaChosen)]
pub struct Chosen {
    /// The protocol version both ends speak: the lower of the two.
    pub protocol: u16,
    /// For each API both ends run, the highest version both of them know.
    pub apis: BTreeMap<String, u16>,
}

/// Settles which version of each API `ours` and `theirs` both run.
///
/// The protocol is the lower of the two: neither end can hold to a promise the other made but
/// it did not. An API is chosen only when both ends name it, at the highest version both know
/// that does not rise above that protocol, so the choice is the newest behavior the two can
/// actually share rather than the newest either has.
///
/// The function is symmetric: `select(a, b)` and `select(b, a)` choose the same table, which is
/// what lets both ends run it over the same two tables and carry on without agreeing again.
///
/// # Errors
///
/// Returns [`ActionError::NoCommonVersion`] when no API is shared at a usable version, since
/// there is then nothing this pair can do for each other.
pub fn select(ours: &Supported, theirs: &Supported) -> Result<Chosen, ActionError> {
    let protocol = ours.protocol.min(theirs.protocol);

    let mut apis = BTreeMap::new();
    for (api, versions) in &ours.apis {
        let Some(theirs) = theirs.apis.get(api) else {
            continue;
        };

        let shared = versions
            .iter()
            .filter(|version| **version <= protocol && theirs.contains(version))
            .max();

        if let Some(version) = shared {
            apis.insert(api.clone(), *version);
        }
    }

    if apis.is_empty() {
        return Err(ActionError::NoCommonVersion {
            ours: ours.clone(),
            theirs: theirs.clone(),
        });
    }

    Ok(Chosen { protocol, apis })
}

#[cfg(test)]
mod tests {
    use super::{Chosen, PROTOCOL_VERSION, Supported, select};
    use crate::ActionError;

    /// A table of one end: a protocol and the versions of each API it knows.
    fn supported(protocol: u16, apis: &[(&str, &[u16])]) -> Supported {
        let apis = apis
            .iter()
            .map(|(api, versions)| ((*api).to_owned(), versions.to_vec()))
            .collect();

        Supported { protocol, apis }
    }

    #[test]
    fn a_table_is_built_from_the_rows_with_the_highest_version_first() {
        let rows = [
            ("sync-all", 1, 1),
            ("pack", 2, 30),
            ("pack", 1, 22),
            ("handshake", 1, 0),
        ];

        let table = Supported::from_rows(&rows);

        assert_eq!(table.protocol, PROTOCOL_VERSION);
        assert_eq!(table.apis["pack"], vec![2, 1]);
        assert_eq!(table.apis["sync-all"], vec![1]);
        assert_eq!(table.apis["handshake"], vec![1]);
    }

    #[test]
    fn a_repeated_row_does_not_make_one_version_look_like_two() {
        let table = Supported::from_rows(&[("pack", 1, 22), ("pack", 1, 23)]);

        assert_eq!(table.apis["pack"], vec![1]);
    }

    #[test]
    fn the_highest_version_both_ends_know_is_chosen() {
        let ours = supported(2, &[("pack", &[3, 2, 1]), ("handshake", &[1])]);
        let theirs = supported(2, &[("pack", &[2, 1]), ("handshake", &[1])]);

        let chosen = select(&ours, &theirs).unwrap();

        assert_eq!(
            chosen,
            Chosen {
                protocol: 2,
                apis: [("handshake".to_owned(), 1), ("pack".to_owned(), 2)]
                    .into_iter()
                    .collect(),
            }
        );
    }

    #[test]
    fn the_lower_protocol_version_wins() {
        let ours = supported(2, &[("pack", &[3, 2, 1])]);
        let theirs = supported(1, &[("pack", &[2, 1])]);

        let chosen = select(&ours, &theirs).unwrap();

        assert_eq!(chosen.protocol, 1);
        // Version 2 is above what the two agreed to speak, so the older one is what they share.
        assert_eq!(chosen.apis["pack"], 1);
    }

    #[test]
    fn an_api_only_one_end_knows_is_left_out() {
        let ours = supported(1, &[("pack", &[1]), ("handshake", &[1])]);
        let theirs = supported(1, &[("handshake", &[1])]);

        let chosen = select(&ours, &theirs).unwrap();

        assert_eq!(chosen.apis.len(), 1);
        assert_eq!(chosen.apis["handshake"], 1);
    }

    #[test]
    fn an_api_with_no_version_below_the_shared_protocol_is_left_out() {
        let ours = supported(1, &[("pack", &[2]), ("handshake", &[1])]);
        let theirs = supported(1, &[("pack", &[2]), ("handshake", &[1])]);

        let chosen = select(&ours, &theirs).unwrap();

        assert!(!chosen.apis.contains_key("pack"));
        assert_eq!(chosen.apis["handshake"], 1);
    }

    #[test]
    fn two_ends_that_share_nothing_are_refused() {
        let ours = supported(1, &[("pack", &[1])]);
        let theirs = supported(1, &[]);

        let error = select(&ours, &theirs).unwrap_err();

        assert!(matches!(error, ActionError::NoCommonVersion { .. }));
    }

    #[test]
    fn both_ends_choose_the_same_table_whichever_way_round_they_ask() {
        let ours = supported(2, &[("pack", &[3, 1]), ("handshake", &[1])]);
        let theirs = supported(1, &[("pack", &[2, 1]), ("handshake", &[1])]);

        assert_eq!(
            select(&ours, &theirs).unwrap(),
            select(&theirs, &ours).unwrap()
        );
    }
}
