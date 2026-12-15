//! Who holds what, as the fetched copy of a Vault's Layout remembers it.
//!
//! Ownership lives upstream, the Vault's Layout says who holds what, and a Workspace keeps only
//! the copy a fetch wrote. That is enough for the one question a reading of the tree asks: which of
//! the changes are not this account's to make.
//!
//! Three things are answered with "no one is in the way" rather than with a refusal: a Layout that
//! tracks no Vault, a copy that was never fetched, and a run with no account bound. None of them is
//! a reason to call a change someone else's, and a reading that guessed otherwise would refuse work
//! it has no grounds to refuse.

use std::collections::BTreeMap;

use rorolala_layout::{Layout, LayoutError, LayoutPath};
use rorolala_utils_constants::VAULT_LAYOUT_NAME;
use rorolala_workspace::Workspace;
use rorolala_workspace_analyze::TreeDiff;
use uuid::Uuid;

/// The Vault the Layout being worked in tracks, when it tracks one.
#[must_use]
pub fn tracked_vault(workspace: &Workspace) -> Option<String> {
    workspace.layout_track().ok().flatten()
}

/// The fetched copy of the Vault's own Layout, when one is here to read.
///
/// It is what upstream says about an entry: who holds it, and which version it is at. A Layout that
/// tracks no Vault, and a copy that was never fetched, both answer nothing, opening a copy makes one
/// where none is there, so what was not fetched is not a copy with nothing in it.
#[must_use]
pub fn vault_copy(workspace: &Workspace) -> Option<Layout> {
    open_copy(workspace, tracked_vault(workspace).as_deref())
        .ok()
        .flatten()
}

/// The fetched copy of a Vault's Layout, reporting a copy that is there but cannot be read.
///
/// [`vault_copy`] answers nothing for a copy that does not open, which is what a reader showing
/// what it can is left with; a reading that splits changes by whose they are has to tell a broken
/// copy from an absent one, since the first is a failure and the second is no owner at all.
pub(crate) fn open_copy(
    workspace: &Workspace,
    vault: Option<&str>,
) -> Result<Option<Layout>, LayoutError> {
    let Some(vault) = vault else {
        return Ok(None);
    };
    let Some(dir) = workspace.readonly_layout_copy(vault, VAULT_LAYOUT_NAME) else {
        return Ok(None);
    };

    #[cfg(test)]
    counted::count_open();

    Layout::open(&dir).map(Some)
}

/// The version the tracked Vault's fetched Layout records for `id`.
///
/// An entry upstream does not name, or one it has never had a version for, answers nothing: there is
/// no origin for a chain to be read from.
#[must_use]
pub fn upstream_version(workspace: &Workspace, id: Uuid) -> Option<[u8; 32]> {
    let copy = vault_copy(workspace)?;
    let version = copy.entry(id)?.version();

    (version != [0; 32]).then_some(version)
}

/// The content changes that are not `me`'s to record, split by who stands in the way.
///
/// An entry another account holds is one this side cannot record, and the two sides have to agree
/// before it can be. An entry nobody holds is one this side may have, once it is claimed: saying the
/// two are the same thing would tell a reader to ask somebody when there is nobody to ask.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Unowned {
    /// Paths the fetched copy says another account holds.
    pub held: Vec<String>,

    /// Paths the fetched copy leaves unheld, which this account would have to claim first.
    pub unclaimed: Vec<String>,
}

/// The paths among the tree's content changes that the fetched copy says are not `me`'s to make.
///
/// The changes counted are the ones the Layout names: a path that changed where it was, and the
/// destination of a move that was edited as well. The latter is what the entry is known by *where
/// it was*, a move is not recorded until the file is, so that is where its holder is read.
///
/// A `Uuid` the copy does not name is one upstream does not hold yet, so nothing there is in the
/// way of changing it; and a `Vault` or an account that is not there is nothing to judge by.
///
/// # Errors
///
/// Returns [`LayoutError`] when a copy that is there cannot be read.
pub fn unowned(
    workspace: &Workspace,
    local: &Layout,
    vault: Option<&str>,
    me: Option<&str>,
    diff: &TreeDiff,
) -> Result<Vec<String>, LayoutError> {
    let split = split(workspace, local, vault, me, diff)?;
    let mut all = split.held;

    all.extend(split.unclaimed);

    Ok(all)
}

/// The paths among the tree's content changes that are not `me`'s to make, and who stands in the way.
///
/// See [`unowned`] for what a path counts as, and [`Unowned`] for why the two reasons are told apart.
///
/// # Errors
///
/// Returns [`LayoutError`] when a copy that is there cannot be read.
pub fn split(
    workspace: &Workspace,
    local: &Layout,
    vault: Option<&str>,
    me: Option<&str>,
    diff: &TreeDiff,
) -> Result<Unowned, LayoutError> {
    let (Some(vault), Some(me)) = (vault, me) else {
        return Ok(Unowned::default());
    };

    let copy = open_copy(workspace, Some(vault))?;

    Ok(split_with_copy(local, Some(me), diff, copy.as_ref()))
}

/// The paths among the tree's content changes that are not `me`'s to make, read against a copy that
/// is already open.
///
/// It is the shared half of [`split`], [`unowned`] and a reading that opens the copy once and asks
/// its ownership, standing and base questions of that one copy.
pub(crate) fn split_with_copy(
    local: &Layout,
    me: Option<&str>,
    diff: &TreeDiff,
    copy: Option<&Layout>,
) -> Unowned {
    let (Some(me), Some(copy)) = (me, copy) else {
        return Unowned::default();
    };

    let moved_from: BTreeMap<&str, &LayoutPath> = diff
        .renamed
        .iter()
        .map(|rename| (rename.to.as_str(), &rename.from))
        .collect();

    let mut split = Unowned::default();

    for path in &diff.modified {
        let named = moved_from.get(path.as_str()).copied().unwrap_or(path);
        let Some(id) = local.id_of(named) else {
            continue;
        };
        let Some(data) = copy.entry(id) else {
            continue;
        };

        match data.owner() {
            Some(owner) if owner == me => {}
            Some(_) => split.held.push(path.as_str().to_owned()),
            None => split.unclaimed.push(path.as_str().to_owned()),
        }
    }

    split
}

/// How many fetched copies a test's reading opened, so a test can prove it opened one.
#[cfg(test)]
pub(crate) mod counted {
    use std::cell::Cell;

    thread_local! {
        static OPENS: Cell<usize> = const { Cell::new(0) };
    }

    /// Forgets every open counted so far on this thread.
    pub(crate) fn reset() {
        OPENS.with(|count| count.set(0));
    }

    /// How many copies were opened on this thread since the last reset.
    pub(crate) fn opens() -> usize {
        OPENS.with(Cell::get)
    }

    pub(super) fn count_open() {
        OPENS.with(|count| count.set(count.get() + 1));
    }
}
