//! Content a run brings from the Vaults it can reach, at the moment it is needed.
//!
//! A Layout names versions, and a version is only a meaning once the store holds what it stored.
//! Which is what a run that writes a version's content back (a pull, a restore, a bring) has to
//! have in front of it, and what it should not pay for until then: a Vault is reached for one
//! object that is not here, not for a whole store that mostly is.
//!
//! Bringing one object is [`action_sync_hashes`](crate::daemon::action_sync_hashes_async),
//! which carries the named keys both ways and asks nothing about the rest. Which Vault to ask is
//! not fixed: every Vault the Workspace has bound is a candidate, and since a key is the hash of its
//! content, any of them holding it hands back the same object. The one the run named is asked first,
//! and what it cannot cover is asked of the others.
//!
//! Asking costs a connection, so the asking is planned: each candidate is asked whether it holds the
//! target keys that are still missing, one answer per key, and what is left is taken from whichever
//! candidate covers the most of it, so the fewest Vaults are reached. A candidate that cannot be
//! reached, or that answers with none of what is left, is passed over rather than waited on.
//!
//! One connection is one pass: a key names the whole of what it names, and the side holding it is the
//! one that expands it, so a content kept as chunks crosses with its manifest in the same exchange as
//! one kept whole. What a Vault keeps is not something this side has to learn before it can ask, which
//! is why asking is one exchange rather than a discovery and a fetching of what it discovered.
//!
//! What was brought is answered by [`Sources::took`], for the caller to say: a fetch a run did not
//! make is one it does not report, and an offline run makes none at all.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::auth::Account;
use crate::daemon::{SyncHashesRequest, action_remote_presence_async, action_sync_hashes_async};
use crate::protocol::VaultAddress;
use crate::storage::{Key, Presence, StorageSet};
use crate::tree::{MAX_DEPTH, NodeEntryKind, TreeEntry, TreeNode, TreeStructure};
use crate::workspace::Workspace;
use log::{debug, trace, warn};
use rorolala_utils_progress::Progress;

/// One Vault a run may ask.
struct Candidate {
    /// The name the Workspace knows it by, for what the run says about the fetch.
    name: String,
    /// Where it answers.
    address: VaultAddress,
}

/// What asking one candidate has come to.
#[derive(Default, Clone)]
struct Asked {
    /// What it said about each target key it was asked for, one entry per key asked about.
    ///
    /// A key absent here has not been asked about yet, so a later ask sends only the keys this
    /// candidate has not answered for.
    held: HashMap<Key, bool>,
    /// Whether asking it failed, so it is passed over for the rest of the run rather than reached
    /// again for every new target key.
    unreachable: bool,
    /// Whether what is left has already been asked of it, so it is not reached again.
    used: bool,
    /// How many objects it actually handed over, for the one line the run says.
    brought: usize,
}

/// The Vaults a run may bring content from, and what it has to say about doing so.
///
/// What the fetches come to is kept behind a [`RefCell`], since a run consults the same sources from
/// wherever it happens to read content, a restore writes many files through one borrow, a sync
/// reads one object per entry, and the asking is the same cache to all of them.
pub struct Sources<'a> {
    /// The Workspace the exchange is spoken from.
    workspace: &'a Workspace,
    /// The account the exchange is spoken as.
    account: &'a Account,
    /// Whether the run may reach a Vault at all.
    offline: bool,
    /// The Vaults to ask, the one the run named first.
    candidates: Vec<Candidate>,
    /// What asking them has come to.
    asked: RefCell<Vec<Asked>>,
    /// What the exchanges say about themselves while they run, which is nothing unless a caller
    /// hands one in, see [`Sources::reporting`].
    progress: Progress,
    /// The runtime the exchanges are waited on: a command is not asynchronous, and this one is made
    /// where the fetches are rather than borrowed, since a command that fetches has no other.
    runtime: tokio::runtime::Runtime,
    /// How many reads a transfer keeps in flight, which is never less than one.
    concurrency: usize,
}

impl<'a> Sources<'a> {
    /// The Vaults a run may ask, in the order they are asked.
    ///
    /// # Errors
    ///
    /// Returns a message when the runtime the exchanges are waited on could not be made.
    pub fn new(
        workspace: &'a Workspace,
        account: &'a Account,
        candidates: Vec<(String, VaultAddress)>,
        offline: bool,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
        let candidates: Vec<Candidate> = candidates
            .into_iter()
            .map(|(name, address)| Candidate { name, address })
            .collect();
        let asked = vec![Asked::default(); candidates.len()];

        debug!(
            target: "rola::network",
            "{} candidates, offline: {offline}",
            candidates.len()
        );

        Ok(Self {
            workspace,
            account,
            offline,
            candidates,
            asked: RefCell::new(asked),
            progress: Progress::silent(),
            runtime,
            concurrency: 1,
        })
    }

    /// Spreads a transfer of many keys over this many reads at once.
    ///
    /// A run that names none keeps the number the sync primitive reads at once by default;
    /// `--concurrency` is what this is handed. It is one connection either way: what a transfer
    /// spreads over is the reads its sending side keeps in flight, not the connections it opens.
    #[must_use]
    pub fn with_concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);

        self
    }

    /// Hands in the progress the exchanges say themselves to, so a watched run shows a bar while
    /// content moves.
    ///
    /// A run that is not being watched hands nothing, and the exchanges say nothing: a transfer of
    /// many keys is worth a bar, and leaving it silent is what a run that asked for no bars gets.
    #[must_use]
    pub fn reporting(mut self, progress: Progress) -> Self {
        self.progress = progress;

        self
    }

    /// Brings `keys` here from whichever Vaults hold them, so a read that wants one finds it.
    ///
    /// A key that is already here is not asked about, and nothing is asked at all when the run is
    /// offline or has no Vault to ask: the store is read either way, so what is reported missing is
    /// what is genuinely not here rather than what the run could not ask for. That is what lets a
    /// bring of content the store already holds finish without a Vault, which is the offline path a
    /// cached entry takes. A Vault that cannot be reached is passed over, so a fetch that cannot be
    /// made is not a failure of the run, it is one more thing that was not brought.
    ///
    /// What is answered is the keys that were wanted and are still not here, so that a caller which
    /// needs them, a bring handing over a version, says so rather than leaving a version behind
    /// that nothing can produce.
    pub fn bring(&self, store: &StorageSet, keys: &[Key]) -> Vec<Key> {
        if keys.is_empty() {
            return Vec::new();
        }

        let mut left = self.missing(store, keys);
        if left.is_empty() || self.offline || self.candidates.is_empty() {
            return left;
        }

        // `used` says a candidate was asked for the keys of this call, not that it may never be asked
        // again: a tree asks several times, once per node level, once for the tree positions a level
        // reaches and once for the content the structure names. Each ask has to reach the same Vault
        // the earlier ones did.
        for asked in self.asked.borrow_mut().iter_mut() {
            asked.used = false;
        }

        // Ask the candidates in order, and stop asking as soon as what has been seen covers what is
        // left: a Vault that is never asked is a Vault never reached.
        for index in 0..self.candidates.len() {
            if self.covered(&left) {
                break;
            }

            self.ask(index, &left);
        }

        // Take what is left from whichever candidate covers the most of it, and ask again with what
        // is still missing: a candidate that answered with nothing is one more that was no use.
        while !left.is_empty() {
            let choice = {
                let asked = self.asked.borrow();

                chooser(&asked, &left)
            };
            let Some((index, wanted)) = choice else {
                debug!(
                    target: "rola::network",
                    "no candidate covers the {} keys left",
                    left.len()
                );

                break;
            };
            debug!(
                target: "rola::network",
                "asking {} for {} keys",
                self.candidates[index].name,
                wanted.len()
            );

            let before = left.len();

            self.carry(index, &wanted);
            left = self.missing(store, &left);
            self.asked.borrow_mut()[index].brought += before - left.len();
        }

        // What is still missing is what asking came to: a caller that needs the content says so
        // rather than finding out later that a version it was handed cannot be produced.
        left
    }

    /// Sends `keys` to the Vault the run is speaking to.
    ///
    /// This is the one direction with nowhere to fall back to: a version the Vault is to name has to
    /// be in the Vault's own store, so content that cannot be sent there is a failure of the run
    /// rather than something another Vault could stand in for.
    ///
    /// What is answered with is how many units crossed: one per key kept whole, and a manifest and
    /// its chunks for one kept cut, which is what the Vault was actually handed. It is what the
    /// caller says moved, so it counts what was sent rather than what was asked for.
    ///
    /// # Errors
    ///
    /// Returns the exchange's own failure as a message.
    pub fn send(&self, store: Option<&StorageSet>, keys: &[Key]) -> Result<usize, String> {
        let Some(primary) = self.candidates.first() else {
            return Ok(0);
        };
        if keys.is_empty() {
            return Ok(0);
        }

        // A bare key is the whole of what it names, and the side holding it is the one that expands
        // it: the Vault records this side's manifest and takes its chunks rather than cutting the
        // content over again, and one pass carries it either way.
        let units = self.unit_count(store, keys);
        let tokens: Vec<String> = keys.iter().map(Key::hex).collect();

        self.exchange(&primary.address.to_string(), &tokens)
            .map(|()| units)
    }

    /// How many units of stored content `keys` are: one per key kept whole, and a manifest and its
    /// chunks for one kept cut.
    ///
    /// This is what the run says moved, so it is counted from what is here rather than from what
    /// crossed: the exchange answers how many reads it was granted, not what it carried.
    fn unit_count(&self, store: Option<&StorageSet>, keys: &[Key]) -> usize {
        let Some(store) = store else {
            return keys.len();
        };

        keys.iter()
            .map(|key| match self.runtime.block_on(store.manifest_of(key)) {
                Ok(Some(manifest)) => manifest.len().saturating_add(1),
                _ => 1,
            })
            .sum()
    }

    /// Brings every node of the tree whose root is `root`, and answers the structure they make.
    ///
    /// The root is asked for when it is not here, and the missing nodes of each level are asked for
    /// together before the next level is read, so a tree costs one exchange per level rather than
    /// one per directory. `None` is a key no Vault holds a node under, which is what a caller that
    /// does not know whether a content is a tree sees.
    ///
    /// # Errors
    ///
    /// Returns the key of the node that could not be read after it was asked for.
    pub fn bring_tree(&self, store: &StorageSet, root: Key) -> Result<Option<TreeStructure>, Key> {
        self.bring_trees(store, &[root])
            .into_iter()
            .next()
            .unwrap_or(Ok(None))
    }

    /// Brings every tree in `roots`, one level at a time, answering one structure per root.
    ///
    /// The missing nodes of all roots at one level cross in a single bring, so several trees that
    /// are asked for together share the exchanges each would otherwise make. Each answer is
    /// `Ok(None)` for a root no Vault holds a node under, `Err(key)` for a node a tree names and
    /// cannot have, and otherwise the structure the tree makes; the answers follow the order of
    /// `roots`.
    pub fn bring_trees(
        &self,
        store: &StorageSet,
        roots: &[Key],
    ) -> Vec<Result<Option<TreeStructure>, Key>> {
        let mut builds: Vec<TreeBuild> = roots.iter().map(|_| TreeBuild::default()).collect();
        let mut frontier: Vec<(usize, Key, String, usize)> = roots
            .iter()
            .enumerate()
            .map(|(root, key)| (root, *key, String::new(), 0))
            .collect();

        while !frontier.is_empty() {
            // A node deeper than the bound is a tree this side cannot put back, and naming it is
            // what the caller is told rather than reading a tree that goes on for ever.
            let mut current: Vec<(usize, Key, String, usize)> = Vec::with_capacity(frontier.len());
            for entry in frontier {
                if builds[entry.0].failure.is_some() {
                    continue;
                }
                if entry.3 > MAX_DEPTH {
                    builds[entry.0].failure = Some(entry.1);
                    continue;
                }
                current.push(entry);
            }
            if current.is_empty() {
                break;
            }

            // Read what is here and collect what is not: the missing nodes of this level cross in
            // one bring rather than one exchange per node.
            let mut nodes: Vec<Option<TreeNode>> = current
                .iter()
                .map(|(_, key, _, _)| read_node(store, &self.runtime, *key))
                .collect();
            let mut need: Vec<Key> = current
                .iter()
                .zip(&nodes)
                .filter_map(|((_, key, _, _), node)| node.is_none().then_some(*key))
                .collect();
            need.sort_unstable();
            need.dedup();

            if !need.is_empty() {
                let _ = self.bring(store, &need);
                for ((_, key, _, _), node) in current.iter().zip(nodes.iter_mut()) {
                    if node.is_none() {
                        *node = read_node(store, &self.runtime, *key);
                    }
                }
            }

            let mut next: Vec<(usize, Key, String, usize)> = Vec::new();
            for ((root, key, prefix, depth), node) in current.into_iter().zip(nodes) {
                let Some(node) = node else {
                    if depth == 0 {
                        // A root that is not a node is content of another kind, while a node a
                        // tree names and cannot have is a tree this side cannot put back.
                        continue;
                    }
                    builds[root].failure = Some(key);

                    continue;
                };

                if depth == 0 {
                    builds[root].rooted = true;
                    builds[root].description = node.description().copied();
                }

                for entry in node.entries() {
                    let at = if prefix.is_empty() {
                        entry.name().to_owned()
                    } else {
                        format!("{prefix}/{}", entry.name())
                    };

                    match entry.kind() {
                        NodeEntryKind::File { mode, storage } => {
                            builds[root]
                                .entries
                                .push(TreeEntry::file(at, *mode, *storage));
                        }
                        NodeEntryKind::Symlink { target } => {
                            builds[root]
                                .entries
                                .push(TreeEntry::symlink(at, target.clone()));
                        }
                        NodeEntryKind::Entry { record } => {
                            builds[root]
                                .entries
                                .push(TreeEntry::entry(at, record.clone()));
                        }
                        NodeEntryKind::Directory { node } => {
                            builds[root].entries.push(TreeEntry::directory(at.clone()));
                            next.push((root, *node, at, depth + 1));
                        }
                    }
                }
            }
            frontier = next;
        }

        builds
            .into_iter()
            .enumerate()
            .map(|(at, build)| {
                if let Some(key) = build.failure {
                    return Err(key);
                }
                if !build.rooted {
                    return Ok(None);
                }

                TreeStructure::build(build.description, build.entries)
                    .map(Some)
                    .map_err(|_| roots[at])
            })
            .collect()
    }

    /// Brings everything `structure` names inside itself, answering the content keys it named.
    ///
    /// A structure names the description and every file it holds, and a position in it names what it
    /// projects to: the content of a file pin is among those keys already, and a tree pin names
    /// another node tree, which is brought in at the same level as every other projection beside
    /// it. A tree arrives one directory level at a time, and the projection roots of one level
    /// share a single bring.
    pub fn bring_structure(&self, store: &StorageSet, structure: &TreeStructure) -> Vec<Key> {
        let mut inside = Vec::new();
        let mut seen = HashSet::new();
        let mut level = Vec::new();
        gather_level(structure, &mut inside, &mut seen, &mut level);

        while !level.is_empty() {
            let brought = self.bring_trees(store, &level);
            let mut next = Vec::new();
            for result in brought {
                if let Ok(Some(nested)) = result {
                    gather_level(&nested, &mut inside, &mut seen, &mut next);
                }
            }
            level = next;
        }

        inside.sort_unstable();
        inside.dedup();

        if !inside.is_empty() {
            self.bring(store, &inside);
        }

        inside
    }

    /// Whether there is a Vault to ask at all.
    ///
    /// A run with no candidate has nowhere to bring anything from, which is not the same as a run
    /// that asked and was not answered: the first says the content never had a way here, the second
    /// says it had one and did not come. A caller that fails on what it did not get needs to know
    /// which it is, or a local bring is accused of a fetch it never made.
    #[must_use]
    pub const fn can_ask(&self) -> bool {
        !self.candidates.is_empty()
    }

    /// What each Vault handed over, in the order they were asked.
    ///
    /// A Vault that brought nothing is left out: a run that needed no fetch is one with nothing to
    /// report, and an offline run is one that never looked.
    #[must_use]
    pub fn took(&self) -> Vec<(String, usize)> {
        let asked = self.asked.borrow();

        self.candidates
            .iter()
            .zip(asked.iter())
            .filter(|(_, asked)| asked.brought > 0)
            .map(|(candidate, asked)| (candidate.name.clone(), asked.brought))
            .collect()
    }

    /// Which of `keys` are not here.
    ///
    /// A store that cannot answer is read as holding none of them: what is asked of a Vault and
    /// turns out to be here anyway costs a look-up and nothing else, while the other way round would
    /// leave content that is needed behind.
    fn missing(&self, store: &StorageSet, keys: &[Key]) -> Vec<Key> {
        let presence = match self.runtime.block_on(store.contains_keys(keys)) {
            Ok(presence) => presence,
            Err(error) => {
                warn!(target: "rola::network", "cannot read the store: {error}");

                return keys.to_vec();
            }
        };

        keys.iter()
            .enumerate()
            .filter(|(index, _)| !presence.held(*index))
            .map(|(_, key)| *key)
            .collect()
    }

    /// Asks a candidate which of the target `keys` it holds, once per key.
    ///
    /// Only the keys this candidate has not been asked about cross: a candidate asked earlier for
    /// some targets keeps those answers, and a new target costs one presence exchange over the new
    /// keys alone.
    fn ask(&self, index: usize, keys: &[Key]) {
        let targets: Vec<Key> = {
            let asked = self.asked.borrow();
            let asked = &asked[index];

            if asked.unreachable {
                return;
            }

            keys.iter()
                .copied()
                .filter(|key| !asked.held.contains_key(key))
                .collect()
        };
        if targets.is_empty() {
            return;
        }

        let address = self.candidates[index].address.clone();
        let words: Vec<String> = targets.iter().map(Key::hex).collect();
        let answer = self.runtime.block_on(action_remote_presence_async(
            self.workspace,
            self.account,
            address.to_string(),
            words,
            self.progress.clone(),
        ));

        match answer {
            Ok(bytes) => {
                let presence = Presence::from(bytes);
                let mut asked = self.asked.borrow_mut();
                let held = &mut asked[index].held;
                for (at, key) in targets.iter().enumerate() {
                    held.insert(*key, presence.held(at));
                }
            }
            Err(error) => {
                warn!(
                    target: "rola::network",
                    "cannot ask the Vault {} what it holds: {error}",
                    self.candidates[index].name
                );
                self.asked.borrow_mut()[index].unreachable = true;
            }
        }
    }

    /// Whether what has been seen covers every key still left.
    ///
    /// What is asked about is the Vaults *together*: one of them covering a key and another the
    /// next is the whole of what is missing being covered, and asking further Vaults would be
    /// reaching for what is already accounted for.
    fn covered(&self, left: &[Key]) -> bool {
        let asked = self.asked.borrow();

        left.iter()
            .all(|key| asked.iter().any(|asked| asked.held.get(key) == Some(&true)))
    }

    /// Asks a candidate for the named keys, and marks it as used.
    ///
    /// A bare key is the whole of what it names, the manifest and the chunks it names, or the object
    ///, and the side holding it is the one that expands it. So one pass brings a content kept as
    /// chunks as readily as one kept whole, and what the Vault keeps is not something this side has
    /// to learn first.
    ///
    /// A failure carries no further than the next candidate: what did not arrive is still missing,
    /// and the loop asks whichever candidate is left.
    fn carry(&self, index: usize, keys: &[Key]) {
        self.asked.borrow_mut()[index].used = true;

        let tokens: Vec<String> = keys.iter().map(Key::hex).collect();
        let address = self.candidates[index].address.to_string();

        trace!(
            target: "rola::network",
            "asking {} for {} keys",
            address,
            tokens.len()
        );

        // What a candidate did not hand over is still missing, and the next one is asked for it: a
        // failure here is one more thing not brought rather than the end of the run.
        if let Err(error) = self.exchange(&address, &tokens) {
            warn!(
                target: "rola::network",
                "cannot bring content from {}: {error}",
                self.candidates[index].name
            );
        }
    }

    /// Asks a Vault to make both stores hold what `tokens` names, with this many reads at once.
    ///
    /// The ask is one connection: what a transfer spreads over is the reads its sending side keeps in
    /// flight, and the number is carried in the text the exchange reads rather than opened as a
    /// connection each.
    fn exchange(&self, address: &str, tokens: &[String]) -> Result<(), String> {
        if tokens.is_empty() {
            return Ok(());
        }

        let asked = self.concurrency;
        let mut input = format!("c:{asked}\n");
        input.push_str(&tokens.join("\n"));

        self.runtime
            .block_on(action_sync_hashes_async(
                self.workspace,
                self.account,
                address.to_owned(),
                SyncHashesRequest { units: input },
                self.progress.clone(),
            ))
            .map(|_granted| ())
            .map_err(|error| error.to_string())
    }
}

/// What one root's tree is put together from while its levels are read.
#[derive(Default)]
struct TreeBuild {
    /// The root's description key, when its node names one.
    description: Option<Key>,
    /// The entries read from every node so far.
    entries: Vec<TreeEntry>,
    /// Whether the root itself decoded as a node.
    rooted: bool,
    /// The first node that could not be read, when the tree is one this side cannot put back.
    failure: Option<Key>,
}

/// The content keys `structure` names, and the tree projections it holds for the next level.
///
/// A projection already gathered is passed over, so a tree that pins the same structure twice is
/// read once.
fn gather_level(
    structure: &TreeStructure,
    inside: &mut Vec<Key>,
    seen: &mut HashSet<Key>,
    next: &mut Vec<Key>,
) {
    inside.extend(structure.content_keys());

    for entry in structure.entries() {
        let Some(record) = entry.record() else {
            continue;
        };
        if !record.is_tree() {
            continue;
        }

        let projection = *record.projection();
        if seen.insert(projection) {
            next.push(projection);
        }
    }
}

/// The candidate to ask next, and what to ask it for.
///
/// The one covering the most of what is left is the one reached, so a run that needs three objects
/// two Vaults hold ends by visiting one of them rather than both. The first of equals wins, which is
/// the Vault the run named before the ones it did not: the order candidates are kept in is the order
/// they are tried. A candidate that was already asked, or that covers none of what is left, is not
/// chosen while any other can be.
fn chooser(asked: &[Asked], left: &[Key]) -> Option<(usize, Vec<Key>)> {
    let mut best: Option<(usize, Vec<Key>)> = None;

    for (index, asked) in asked.iter().enumerate() {
        if asked.used {
            continue;
        }

        let keys: Vec<Key> = left
            .iter()
            .filter(|key| asked.held.get(key) == Some(&true))
            .copied()
            .collect();
        let better = match &best {
            None => true,
            Some((_, most)) => keys.len() > most.len(),
        };

        if !keys.is_empty() && better {
            best = Some((index, keys));
        }
    }

    best
}

/// The node stored under `key` in `store`, when it holds one this build reads.
fn read_node(store: &StorageSet, runtime: &tokio::runtime::Runtime, key: Key) -> Option<TreeNode> {
    let bytes = runtime.block_on(store.read_tree(&key)).ok()?;

    TreeNode::decode(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use rorolala_utils_location::Locate as _;

    use super::*;

    /// A key that is told apart from another by its digest alone.
    fn key(seed: u8) -> Key {
        Key::new([seed; 32])
    }

    /// A candidate that was asked about `keys` and said it holds each of them.
    fn holds(keys: &[u8]) -> Asked {
        Asked {
            held: keys.iter().copied().map(|seed| (key(seed), true)).collect(),
            ..Asked::default()
        }
    }

    /// The candidate that covers the most of what is left is the one asked.
    #[test]
    fn the_candidate_covering_the_most_is_chosen() {
        let asked = [holds(&[1]), holds(&[1, 2])];
        let (index, wanted) = chooser(&asked, &[key(1), key(2)]).unwrap();

        assert_eq!(index, 1);
        assert_eq!(wanted, vec![key(1), key(2)]);
    }

    /// Two candidates that cover as much are told apart by the order they are tried in, which is
    /// the one the run named first.
    #[test]
    fn an_equal_choice_goes_to_the_first() {
        let asked = [holds(&[1, 2]), holds(&[1, 2])];
        let (index, _) = chooser(&asked, &[key(1), key(2)]).unwrap();

        assert_eq!(index, 0);
    }

    /// What a candidate that was already asked covered is not asked of it again.
    #[test]
    fn a_candidate_already_asked_is_passed_over() {
        let asked = [
            Asked {
                held: std::iter::once((key(1), true)).collect(),
                used: true,
                brought: 1,
                ..Asked::default()
            },
            holds(&[2]),
        ];
        let (index, _) = chooser(&asked, &[key(1), key(2)]).unwrap();

        assert_eq!(index, 1);
    }

    /// A candidate that covers none of what is left is not chosen while another covers any of it,
    /// and nothing is chosen when none of them does.
    #[test]
    fn nothing_is_chosen_when_nothing_covers() {
        let asked = [holds(&[3]), holds(&[4])];

        assert!(chooser(&asked, &[key(1)]).is_none());
    }

    /// A candidate that was never asked has nothing to say.
    #[test]
    fn a_candidate_never_asked_is_not_chosen() {
        let asked = [Asked::default(), holds(&[1])];
        let (index, _) = chooser(&asked, &[key(1)]).unwrap();

        assert_eq!(index, 1);
    }

    /// A candidate that said it does not hold a key is not chosen for it, and a candidate that
    /// holds one key while another holds the next is asked only for what it holds.
    #[test]
    fn a_candidate_answers_only_for_the_keys_it_holds() {
        let asked = [
            Asked {
                held: [(key(1), true), (key(2), false)].into_iter().collect(),
                ..Asked::default()
            },
            Asked {
                held: [(key(1), false), (key(2), true)].into_iter().collect(),
                ..Asked::default()
            },
        ];

        let (first, wanted) = chooser(&asked, &[key(1), key(2)]).unwrap();
        assert_eq!(first, 0);
        assert_eq!(wanted, vec![key(1)]);

        let mut used = asked;
        used[0].used = true;
        let (second, wanted) = chooser(&used, &[key(1), key(2)]).unwrap();
        assert_eq!(second, 1);
        assert_eq!(wanted, vec![key(2)]);
    }

    /// A source with nowhere to ask has nothing to bring and nothing to report.
    #[test]
    fn an_offline_source_asks_nobody() {
        let dir = std::env::temp_dir().join(format!("rola-fetch-offline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        let account = Account::default();
        let sources = Sources::new(&workspace, &account, Vec::new(), true).unwrap();

        assert!(!sources.can_ask());
        assert_eq!(sources.took().len(), 0);

        let store = workspace.get_current_rola_storage().unwrap();
        let key = key(9);
        assert_eq!(sources.bring(&StorageSet::sole(store), &[key]), vec![key]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An offline run still reads the store: content that is here is not reported missing, which is
    /// what lets a bring of a cached entry finish without reaching a Vault.
    #[test]
    fn an_offline_source_reports_only_what_the_store_does_not_hold() {
        let dir = std::env::temp_dir().join(format!("rola-fetch-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        let account = Account::default();
        let sources = Sources::new(&workspace, &account, Vec::new(), true).unwrap();

        let store = StorageSet::sole(workspace.get_current_rola_storage().unwrap());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let held = runtime
            .block_on(store.write_object(b"already here", crate::storage::Codec::Raw))
            .unwrap();
        let absent = key(9);

        let mut missing = sources.bring(&store, &[held, absent]);
        missing.sort_unstable_by_key(Key::hex);

        assert_eq!(missing, vec![absent]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tree of a root and two directories is read from the store as one structure, and the
    /// missing child of a tree with no Vault to ask is reported by the child's key.
    #[test]
    fn a_tree_is_read_level_by_level() {
        let dir = std::env::temp_dir().join(format!("rola-fetch-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let account = Account::default();
        let sources = Sources::new(&workspace, &account, Vec::new(), true).unwrap();
        let store = StorageSet::sole(workspace.get_current_rola_storage().unwrap());
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let leaf = TreeNode::empty();
        let leaf_key = runtime.block_on(store.write_tree(&leaf.encode())).unwrap();
        let root = TreeNode::new(
            None,
            [
                crate::tree::NodeEntry::directory("a", leaf_key),
                crate::tree::NodeEntry::directory("b", leaf_key),
            ],
        )
        .unwrap();
        let root_key = runtime.block_on(store.write_tree(&root.encode())).unwrap();

        let structure = sources
            .bring_tree(&store, root_key)
            .expect("the root reads")
            .expect("the root is a node");
        let paths: Vec<&str> = structure.entries().iter().map(TreeEntry::path).collect();
        assert_eq!(paths, ["a", "b"]);

        // Two roots share the read: one structure each, in the order the roots were given, and a
        // root that is content of another kind is no tree at all.
        let content = runtime
            .block_on(store.write_object(b"a file", crate::storage::Codec::Raw))
            .unwrap();
        let both = sources.bring_trees(&store, &[root_key, leaf_key, content]);
        assert_eq!(both.len(), 3);
        assert!(matches!(&both[0], Ok(Some(structure)) if structure.entries().len() == 2));
        assert!(matches!(&both[1], Ok(Some(structure)) if structure.entries().is_empty()));
        assert!(matches!(&both[2], Ok(None)));

        // A directory whose node is not here is a tree this side cannot put back.
        let absent = key(9);
        let broken =
            TreeNode::new(None, [crate::tree::NodeEntry::directory("lost", absent)]).unwrap();
        let broken_key = runtime
            .block_on(store.write_tree(&broken.encode()))
            .unwrap();
        assert_eq!(sources.bring_tree(&store, broken_key), Err(absent));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A source keeps the concurrency it is given, floors it at one, and reports what was brought.
    #[test]
    fn a_source_keeps_its_settings_and_reports_what_it_brought() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-fetch-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let account = Account::default();
        let address: VaultAddress = "127.0.0.1:1".parse().unwrap();

        let sources = Sources::new(
            &workspace,
            &account,
            vec![("alpha".to_owned(), address)],
            false,
        )
        .unwrap()
        .with_concurrency(0)
        .reporting(Progress::silent());

        assert!(sources.can_ask());
        assert_eq!(sources.concurrency, 1);
        assert_eq!(sources.took().len(), 0);

        sources.asked.borrow_mut()[0].brought = 3;
        assert_eq!(sources.took(), vec![("alpha".to_owned(), 3)]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nothing crosses when there is no Vault to send to or no key to send.
    #[test]
    fn a_send_with_no_candidate_or_no_key_crosses_nothing() {
        let dir = std::env::temp_dir().join(format!("rola-cov-fetch-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let account = Account::default();
        let address: VaultAddress = "127.0.0.1:1".parse().unwrap();

        let nowhere = Sources::new(&workspace, &account, Vec::new(), false).unwrap();
        assert_eq!(nowhere.send(None, &[key(1)]).unwrap(), 0);

        let named = Sources::new(
            &workspace,
            &account,
            vec![("alpha".to_owned(), address)],
            false,
        )
        .unwrap();
        assert_eq!(named.send(None, &[]).unwrap(), 0);

        let store = StorageSet::sole(workspace.get_current_rola_storage().unwrap());
        assert!(named.send(Some(&store), &[key(1), key(2)]).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A candidate that was never asked covers nothing, and asking and carrying mark it.
    #[test]
    fn a_candidate_that_is_asked_covers_what_it_answered() {
        let dir = std::env::temp_dir().join(format!("rola-cov-fetch-asked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let account = Account::default();
        let address: VaultAddress = "127.0.0.1:1".parse().unwrap();

        let sources = Sources::new(
            &workspace,
            &account,
            vec![("alpha".to_owned(), address)],
            false,
        )
        .unwrap();

        assert!(!sources.covered(&[key(1)]));
        assert_eq!(
            sources
                .bring(
                    &StorageSet::sole(workspace.get_current_rola_storage().unwrap()),
                    &[]
                )
                .len(),
            0
        );

        sources.ask(0, &[key(1)]);
        assert!(sources.asked.borrow()[0].unreachable);
        sources.ask(0, &[key(2)]);

        sources.carry(0, &[key(1)]);
        assert!(sources.asked.borrow()[0].used);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
