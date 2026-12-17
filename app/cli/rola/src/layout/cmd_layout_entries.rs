//! The `rola layout entries` command: what a Layout's entries hold.

use librorolala::layout::{Layout, LayoutPath, MutableData};
use librorolala::storage::Key;
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    macros::{
        arg, buffer, chain, command, completion, empty_result, help, metadata, r_eprintln, r_print,
        r_println, render_each, renderer, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResVault, ResWorkspace};
use rorolala_utils_cli_theme::{Column, Role, Table, err_line, trd};
use rust_i18n::t;
use serde::Serialize;
use uuid::Uuid;

use crate::Next;
use crate::complete::{
    cached_layout_uuids, chosen_layout, filling_flag, flag_value, is_flag, layout_uuids, offer,
    strip_written, typing_flag, workspace_layout_names,
};
use crate::exit_codes::{EC_ERR_FORMAT, EC_HELP};
use crate::format::ResFormat;
use crate::hash::{UuidMiss, hash_head, resolve_uuid, uuid_head};
use crate::layout::{ARG_REMOTE, ErrorLayoutArgument, ErrorLayoutUuid, chosen, tracked_vault};
use crate::table;

/// The prefix a remote path carries when the file has been deprecated.
///
/// It is the same marker the Vault-side move works by: a file moved under `@/removed/` reads as
/// deprecated, and everything else reads as live. A local Layout names its own files and never
/// carries the marker, so what is read locally is never deprecated.
const REMOVED_PREFIX: &str = "@/removed/";

/// The Layout to work on; the one being worked in when none is named.
///
/// It names a Layout of the Workspace's. A Vault's own Layout is read with `--remote` instead,
/// which names no Layout at all.
const ARG_LAYOUT: PickerArg<'static, Option<String>> = arg![layout: Option<String>];

/// The `Uuid` to list alone; every entry when none is named.
const ARG_UUID: PickerArg<'static, Option<String>> = arg![uuid: Option<String>];

#[help(buffer)]
pub fn help_layout_entries(_: EntryLayoutEntries, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_entries.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutEntries)]
pub fn desc_layout_entries() -> Description {
    t!("cmd_layout_entries.description").to_string().into()
}

/// Completes what `rola layout entries` can be given next.
///
/// Both words answer flags: `--layout` names a Layout a run can work on, `--remote` reads the
/// Vault's own instead, and `--uuid` names an entry of whichever of the two the line already
/// asked for, or of the one being worked in when it asked for neither.
#[completion(EntryLayoutEntries)]
pub fn complete_layout_entries(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if filling_flag(&ctx, &ARG_LAYOUT) {
        return offer(&ctx, workspace_layout_names(workspace.get_ref()));
    }

    if filling_flag(&ctx, &ARG_UUID) {
        // `--remote` may be written before or after `--uuid`, so the line is read whole rather
        // than only for the word beside the one being filled.
        if ctx.all_words.iter().any(|word| is_flag(word, &ARG_REMOTE)) {
            let Ok(vault_name) = tracked_vault(workspace.get_ref(), remote.get_ref()) else {
                return suggest!();
            };

            return offer(
                &ctx,
                cached_layout_uuids(workspace.get_ref(), remote.get_ref(), &vault_name),
            );
        }

        let named = flag_value(&ctx, &ARG_LAYOUT);
        let Some(layout) = chosen_layout(workspace.get_ref(), vault.get_ref(), named.as_deref())
        else {
            return suggest!();
        };

        return offer(&ctx, layout_uuids(&layout));
    }

    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_LAYOUT: t!("cmd_layout_entries.complete.layout"),
                ARG_REMOTE: t!("cmd_layout.complete.remote"),
                ARG_UUID: t!("cmd_layout_entries.complete.uuid"),
            },
        );
    }

    suggest!()
}

/// Lists what a Layout's entries hold
///
/// Every entry is listed, one that is at no path is listed with an empty one, with the path it is
/// at, the `Uuid` it is known by, the version it is at, and the account that holds it, or a
/// placeholder when nobody does. `--uuid` lists one of them alone, which is how a file is asked
/// after: `deprecated` says whether the Vault has moved it under `@/removed/`.
///
/// `--remote` reads the Vault's own Layout instead of the one being worked in, and cannot be
/// written beside `--layout`: both name which Layout is read, so a run that wrote both is refused
/// rather than answered with either.
///
/// # Errors
///
/// Renders the run-not-in-a-place failure when the run is in neither a Workspace nor a Vault,
/// [`ErrorLayoutUuid`] when the `Uuid` given does not read, [`ErrorLayoutArgument`] when `--remote`
/// is written beside `--layout`, and the argument or not-there failures when the Layout named could
/// not be read.
#[command(node = "layout.entries", entry = EntryLayoutEntries)]
pub fn layout_entries(args: EntryLayoutEntries) -> Next {
    // UNWRAP: Picking flags cannot fail: a flag that is absent is `None`, not an error.
    let (layout, remote, uuid) = args
        .pick(ARG_LAYOUT)
        .pick(ARG_REMOTE)
        .pick(ARG_UUID)
        .unwrap();
    let remote = matches!(remote, Flag::Active);

    // Two answers to one question: `--layout` names a Layout and `--remote` names the Vault's own,
    // so a run that wrote both asked for two of them.
    if remote && layout.is_some() {
        return ErrorLayoutArgument.into();
    }

    StateLayoutEntries {
        layout,
        remote,
        vault: None,
        id: uuid,
        named_only: false,
    }
    .into()
}

/// The state a listing of the entries starts in.
#[derive(Grouped)]
pub struct StateLayoutEntries {
    /// The Layout to read, when one was named.
    layout: Option<String>,
    /// Whether the Vault's own Layout is read rather than the one being worked in.
    remote: bool,
    /// The Vault whose own Layout is read, when the caller has already worked out which.
    vault: Option<String>,
    /// The entry to read alone, when one was named.
    id: Option<String>,
    /// Whether only entries the Layout names at a path are listed.
    named_only: bool,
}

impl StateLayoutEntries {
    /// The state that lists every entry the Layout `layout` names has a path for.
    ///
    /// Naming none reads the one being worked in, which is what the state a run starts in means
    /// anyway; it is public so that a command which lists in another shape, `rola entries`, says
    /// which Layout is read without keeping a second reading of its own. An entry no path names is
    /// left out, since `rola entries` lists paths.
    #[must_use]
    pub fn every(layout: Option<String>) -> Self {
        Self {
            layout,
            remote: false,
            vault: None,
            id: None,
            named_only: true,
        }
    }

    /// The state that lists every entry the Vault `vault`'s own Layout names has a path for.
    ///
    /// It is what a caller that has already resolved the Vault says, so that the reading of which
    /// Vault a Layout tracks is not made twice.
    #[must_use]
    pub fn every_remote(vault: String) -> Self {
        Self {
            layout: None,
            remote: true,
            vault: Some(vault),
            id: None,
            named_only: true,
        }
    }
}

#[chain]
pub fn handle_layout_entries(
    state: StateLayoutEntries,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    format: &mut ResFormat,
) -> Next {
    let StateLayoutEntries {
        layout,
        remote: asked,
        vault: resolved,
        id,
        named_only,
    } = state;

    let remote = if asked {
        let vault = match resolved {
            Some(vault) => vault,
            None => match tracked_vault(workspace.get_ref(), remote.get_ref()) {
                Ok(vault) => vault,
                Err(next) => return next,
            },
        };

        Some(vault)
    } else {
        None
    };

    let layout = match chosen(
        workspace.get_ref(),
        vault.get_ref(),
        layout.as_deref(),
        remote.as_deref(),
    ) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    // A word naming one entry is resolved before anything is listed, so an entry asked for by its
    // whole `Uuid` reads only that entry rather than every one of them.
    let entries = match id {
        Some(word) => match resolve_entry(&layout, &word) {
            Ok(id) => listed_entries(&layout, id, named_only),
            Err(miss) => return ErrorLayoutUuid { uuid: word, miss }.into(),
        },
        None => listed_entries(&layout, None, named_only),
    };

    if format.is_structured() {
        render_each!(&entries);

        return empty_result!();
    }

    format.set(
        "entries",
        entries
            .iter()
            .map(|entry| serde_json::json!(entry))
            .collect(),
    );

    ResultLayoutEntries { entries }.into()
}

/// Reads the `--uuid` word as the entry it names, or as no filter when a head names none.
///
/// A whole `Uuid` is read on its own, so asking after one does not walk the Layout to find it. A
/// head is resolved among the `Uuid`s the Layout holds, which the visitor hands over without
/// copying what the entries contain.
fn resolve_entry(layout: &Layout, word: &str) -> Result<Option<Uuid>, UuidMiss> {
    match resolve_uuid(word, || {
        let mut ids = Vec::new();
        layout.for_each_entry(|id, _| ids.push(id));
        ids
    }) {
        Ok(id) => Ok(Some(id)),
        Err(UuidMiss::Unknown) => Ok(None),
        Err(miss) => Err(miss),
    }
}

/// One entry as a listing shows it, from what it holds and the path it is at.
fn entry_item(id: Uuid, data: &MutableData, path: Option<&LayoutPath>) -> EntryItem {
    let deprecated = path.is_some_and(|path| path.as_str().starts_with(REMOVED_PREFIX));

    EntryItem {
        path: match path {
            None => String::new(),
            Some(path) if path.is_root() => ".".to_owned(),
            Some(path) => path.as_str().to_owned(),
        },
        uuid: id.to_string(),
        version: Key::new(data.version()).hex(),
        owner: data.owner().unwrap_or_default().to_owned(),
        description: data.description().to_owned(),
        deprecated,
    }
}

/// The one entry `id` names, as a listing shows it, or nothing when the Layout holds none.
///
/// It is the whole of what asking after one entry reads: what `id` holds and the path it is at, not
/// every other entry in the Layout.
fn entry_of(layout: &Layout, id: Uuid) -> Option<EntryItem> {
    let data = layout.entry(id)?;
    let path = layout.path_of(id);

    Some(entry_item(id, &data, path.as_ref()))
}

/// Every entry of `layout` as a listing shows it, built one shard at a time.
fn all_entries(layout: &Layout) -> Vec<EntryItem> {
    let mut entries = Vec::new();
    layout.entries_with_paths(|id, data, path| entries.push(entry_item(id, data, path)));

    entries
}

/// The entries a listing shows: one when `id` names one, every entry otherwise, in path order.
///
/// One list is built for both the structured and the plain output, so what `--json` prints is the
/// same entries, in the same order, as what a table or a format string draws.
fn listed_entries(layout: &Layout, id: Option<Uuid>, named_only: bool) -> Vec<EntryItem> {
    let mut entries = id.map_or_else(
        || all_entries(layout),
        |id| entry_of(layout, id).into_iter().collect(),
    );
    if id.is_none() && named_only {
        entries.retain(|entry| !entry.path.is_empty());
    }

    entries.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.uuid.cmp(&right.uuid))
    });

    entries
}

/// One entry, as `layout entries` shows it.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct EntryItem {
    /// The path it is at, empty when it is at none.
    path: String,
    /// The `Uuid` it is known by.
    uuid: String,
    /// The version it is at, as hex.
    version: String,
    /// The account that holds it, empty when none does, which the table draws as a placeholder.
    owner: String,
    /// What it says about itself.
    description: String,
    /// Whether the Vault has deprecated it, by moving it under `@/removed/`.
    deprecated: bool,
}

/// What one entry is drawn as, in the plain listing and in the stream's fallback.
#[renderer(buffer)]
pub fn render_entry_item(item: EntryItem) {
    let owner = if item.owner.is_empty() {
        Role::Muted.paint("-")
    } else {
        Role::Person.paint(&item.owner)
    };
    let path = if item.path.is_empty() {
        Role::Muted.paint("-")
    } else {
        item.path.clone()
    };

    r_println!(
        "{}  {}  {}  {}",
        path,
        Role::Identity.paint(uuid_head(&item.uuid)),
        Role::Revision.paint(hash_head(&item.version)),
        owner
    );
}

/// Result: a Layout's entries were listed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutEntries {
    /// Each entry, in path order.
    entries: Vec<EntryItem>,
}

#[renderer(buffer)]
pub fn render_result_layout_entries(
    result: ResultLayoutEntries,
    format: &ResFormat,
    ec: &mut ResExitCode,
) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    if let Some(drawn) = format.drawn() {
        match drawn {
            Ok(text) => r_print!("{text}"),
            Err(error) => {
                r_eprintln!(
                    "{}",
                    err_line!(t!("format.err_format", reason = error).trim())
                );
                ec.exit_code = EC_ERR_FORMAT;
            }
        }
    } else if result.entries.is_empty() {
        return mingling::RenderResult::default();
    } else {
        let mut drawn = Table::new([
            Column::auto(t!("common.table.path")),
            Column::auto(t!("common.table.uuid")),
            Column::auto(t!("common.table.version")),
            Column::auto(t!("common.table.owner")),
        ]);

        for entry in &result.entries {
            // An entry nobody holds is drawn as the same placeholder as every other table, rather
            // than as an empty cell a reader would take for a value the table failed to work out.
            let owner = if entry.owner.is_empty() {
                table::dash()
            } else {
                table::person(&entry.owner)
            };
            let path = if entry.path.is_empty() {
                table::dash()
            } else {
                table::path(&entry.path)
            };

            drawn.row([
                path,
                table::identity(&entry.uuid),
                table::revision(&entry.version),
                owner,
            ]);
        }

        r_println!("{}", drawn.render());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use librorolala::layout::{Layout, LayoutPath, MutableData};
    use librorolala::storage::Key;
    use uuid::Uuid;

    use super::{entry_item, listed_entries, resolve_entry};
    use crate::hash::UuidMiss;

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-layout-entries-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A path, from text a test can read.
    fn path(text: &str) -> LayoutPath {
        LayoutPath::new(text).expect("a path a Layout could name")
    }

    /// Data an entry is made with.
    fn data(seed: u8, description: &str) -> MutableData {
        MutableData::new(Some("alice".to_owned()), [seed; 32], description.to_owned())
    }

    #[test]
    fn an_entry_item_keeps_the_fields_and_path_a_listing_shows() {
        let id = Uuid::from_u128(0x1234_5678_9abc_def0_1234_5678_9abc_def0);
        let held = data(7, "a drawing");

        let item = entry_item(id, &held, Some(&path("art/hero.psd")));
        assert_eq!(item.path, "art/hero.psd");
        assert_eq!(item.uuid, id.to_string());
        assert_eq!(item.version, Key::new([7; 32]).hex());
        assert_eq!(item.owner, "alice");
        assert_eq!(item.description, "a drawing");
        assert!(!item.deprecated);

        let json = serde_json::to_value(&item).expect("an entry as JSON");
        assert_eq!(json["path"], "art/hero.psd");
        assert_eq!(json["uuid"], id.to_string());
        assert_eq!(json["version"], Key::new([7; 32]).hex());
        assert_eq!(json["owner"], "alice");
        assert_eq!(json["description"], "a drawing");
        assert_eq!(json["deprecated"], serde_json::Value::Bool(false));

        // A path under the removed marker is the one thing that reads as deprecated, and an entry
        // at no path has an empty path, while one at the root is drawn as the directory itself.
        let removed = entry_item(id, &held, Some(&path("@/removed/hero.psd")));
        assert!(removed.deprecated);

        let unplaced = entry_item(id, &held, None);
        assert_eq!(unplaced.path, "");
        assert!(!unplaced.deprecated);

        let root = entry_item(id, &held, Some(&LayoutPath::root()));
        assert_eq!(root.path, ".");
    }

    #[test]
    fn one_named_entry_is_read_alone_from_the_layout() {
        let dir = scratch("one");
        let layout = Layout::open(&dir).expect("a layout");
        let first = Uuid::from_u128(0x1111_1111_1111_1111_1111_1111_1111_1111);
        let second = Uuid::from_u128(0x2222_2222_2222_2222_2222_2222_2222_2222);

        layout.create_entry(first, data(1, "one")).unwrap();
        layout.create_path(&path("b.psd"), first).unwrap();
        layout.create_entry(second, data(2, "two")).unwrap();
        layout.create_path(&path("a.psd"), second).unwrap();

        let entries = listed_entries(&layout, Some(first), false);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].uuid, first.to_string());
        assert_eq!(entries[0].path, "b.psd");
        assert_eq!(entries[0].description, "one");

        // A whole `Uuid` the Layout does not hold names nothing, and asking after it lists nothing.
        let unknown = Uuid::from_u128(0x9999_9999_9999_9999_9999_9999_9999_9999);
        assert!(listed_entries(&layout, Some(unknown), false).is_empty());

        // A whole `Uuid` is read on its own, and a head resolves among the entries.
        let whole = first.to_string();
        assert_eq!(resolve_entry(&layout, &whole).unwrap(), Some(first));
        let head = &whole[..8];
        assert_eq!(head, "11111111");
        assert_eq!(resolve_entry(&layout, head).unwrap(), Some(first));

        // A word that reads as no `Uuid` and no head is refused, and a head naming nothing filters
        // nothing rather than failing.
        assert!(matches!(
            resolve_entry(&layout, "not-a-uuid"),
            Err(UuidMiss::Malformed)
        ));
        assert_eq!(resolve_entry(&layout, "deadbeef").unwrap(), None);
    }

    #[test]
    fn a_uuid_head_that_names_two_entries_is_refused_as_ambiguous() {
        let dir = scratch("ambiguous");
        let layout = Layout::open(&dir).expect("a layout");
        let one = Uuid::from_u128(0xabcd_0000_0000_0000_0000_0000_0000_0001);
        let two = Uuid::from_u128(0xabcd_0000_0000_0000_0000_0000_0000_0002);

        layout.create_entry(one, data(1, "one")).unwrap();
        layout.create_entry(two, data(2, "two")).unwrap();

        assert!(matches!(
            resolve_entry(&layout, "abcd0000"),
            Err(UuidMiss::Ambiguous(candidates)) if candidates.len() == 2
        ));
    }

    #[test]
    fn entries_are_ordered_by_path_and_then_by_uuid() {
        let dir = scratch("order");
        let layout = Layout::open(&dir).expect("a layout");
        let orphan_one = Uuid::from_u128(1);
        let orphan_two = Uuid::from_u128(2);
        let root_id = Uuid::from_u128(3);
        let a_id = Uuid::from_u128(0x10);
        let b_id = Uuid::from_u128(0x20);

        layout
            .create_entry(orphan_one, data(1, "orphan one"))
            .unwrap();
        layout
            .create_entry(orphan_two, data(2, "orphan two"))
            .unwrap();
        layout.create_entry(root_id, data(3, "root")).unwrap();
        layout.create_path(&LayoutPath::root(), root_id).unwrap();
        layout.create_entry(a_id, data(4, "a")).unwrap();
        layout.create_path(&path("a.psd"), a_id).unwrap();
        layout.create_entry(b_id, data(5, "b")).unwrap();
        layout.create_path(&path("b.psd"), b_id).unwrap();

        let entries = listed_entries(&layout, None, false);
        let order: Vec<(&str, String)> = entries
            .iter()
            .map(|item| (item.path.as_str(), item.uuid.clone()))
            .collect();

        assert_eq!(
            order,
            vec![
                ("", orphan_one.to_string()),
                ("", orphan_two.to_string()),
                (".", root_id.to_string()),
                ("a.psd", a_id.to_string()),
                ("b.psd", b_id.to_string()),
            ]
        );

        // What the structured output prints is the same ordered list.
        let json = serde_json::to_value(&entries).expect("the entries as JSON");
        let listed: Vec<(&str, String)> = json
            .as_array()
            .expect("a JSON array of entries")
            .iter()
            .map(|value| {
                (
                    value["path"].as_str().expect("a path"),
                    value["uuid"].as_str().expect("a uuid").to_owned(),
                )
            })
            .collect();
        assert_eq!(listed, order);
    }

    /// A listing of paths leaves out an entry no path names, while a named entry is still found.
    #[test]
    fn a_named_only_listing_leaves_unbound_entries_out() {
        let dir = scratch("named-only");
        let layout = Layout::open(&dir).expect("a layout");
        let orphan = Uuid::from_u128(1);
        let placed = Uuid::from_u128(2);
        let root = Uuid::from_u128(3);

        layout.create_entry(orphan, data(1, "orphan")).unwrap();
        layout.create_entry(placed, data(2, "placed")).unwrap();
        layout.create_path(&path("a.psd"), placed).unwrap();
        layout.create_entry(root, data(3, "root")).unwrap();
        layout.create_path(&LayoutPath::root(), root).unwrap();

        let named = listed_entries(&layout, None, true);
        assert!(named.iter().all(|entry| !entry.path.is_empty()));
        assert_eq!(named.len(), 2);

        let all = listed_entries(&layout, None, false);
        assert!(all.iter().any(|entry| entry.path.is_empty()));
        assert_eq!(all.len(), 3);

        let one = listed_entries(&layout, Some(orphan), true);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].path, "");
    }
}
