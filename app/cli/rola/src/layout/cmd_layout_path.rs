//! The `rola layout path` commands: which path names which entry.
//!
//! These write a Layout's content the way the library's own `Layout` does: a path names a `Uuid`,
//! and what is here is the three ways that naming changes. Nothing is checked beyond what the
//! Layout itself checks, binding a path to an entry that holds nothing is allowed, since this is
//! the layer for writing content by hand.

use librorolala::daemon::{
    EntryRemove, PathMove, RemoveRemotePathRequest, action_move_remote_path,
    action_remove_remote_path,
};
use librorolala::layout::LayoutPath;
use mingling::{
    Grouped, LazyRes, Routable, ShellContext, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, dispatcher, help, metadata, r_eprintln, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResOffline, ResVault, ResWorkspace};
use rorolala_utils_cli_theme::trd;
use rorolala_utils_constants::VAULT_LAYOUT_NAME;
use rust_i18n::t;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{
    chosen_layout, filling_flag, flag_value, layout_paths, layout_uuids, offer, positional,
    strip_written, typing_flag, workspace_layout_names,
};
use crate::error::ErrorOffline;
use crate::exit_codes::EC_HELP;
use crate::keys::account_named;
use crate::layout::{
    ARG_REMOTE, ErrorLayoutArgument, ErrorLayoutFailed, ErrorLayoutHeld, ErrorLayoutMissing,
    ErrorLayoutPathTaken, LayoutDid, ResultLayoutContent, chosen, failed_write, path_of,
    set_cached_path, set_cached_removed, tracked_vault, uuid_of,
};

dispatcher!("layout.path", EntryLayoutPath);

/// Whether the path is archived under `@/removed/` rather than removed.
///
/// It is stated by the one command that reads it, the way `cmd_fsck.rs` states `ARG_FULL`.
const ARG_SOFT: PickerArg<'static, Flag> = arg![soft: Flag];

#[help(buffer)]
pub fn help_layout_path(_: EntryLayoutPath, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_path.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutPath)]
pub fn desc_layout_path() -> Description {
    t!("cmd_layout_path.description").to_string().into()
}

/// Names what `layout path` holds.
///
/// A command the namespace has is matched before this is reached, so what arrives here is a run that
/// named none of them, or one it does not have. Both are a question about the namespace, and both are
/// answered the way [`help_layout_path`] answers.
#[chain]
pub fn handle_layout_path(_: EntryLayoutPath) -> Next {
    ResultLayoutPathHelp.into()
}

/// Result: what `layout path` holds was named.
#[derive(Grouped)]
pub struct ResultLayoutPathHelp;

#[renderer(buffer)]
pub fn render_result_layout_path_help(_: ResultLayoutPathHelp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_path.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[help(buffer)]
pub fn help_layout_path_create(_: EntryLayoutPathCreate, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_path.create_help"),
            "rola layout path"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutPathCreate)]
pub fn desc_layout_path_create() -> Description {
    t!("cmd_layout_path.create_description").to_string().into()
}

/// Completes what `rola layout path create` can be given next.
///
/// The path is one the Layout names and the entry is one it holds, so both are read from the Layout
/// the run would work on; `--layout` is which Layout that is.
#[completion(EntryLayoutPathCreate)]
pub fn complete_layout_path_create(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
) -> Suggest {
    if filling_flag(&ctx, &crate::layout::ARG_LAYOUT) {
        return offer(&ctx, workspace_layout_names(workspace.get_ref()));
    }

    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                crate::layout::ARG_LAYOUT: t!("cmd_layout_path.complete.layout"),
            },
        );
    }

    let Some(layout) = entry_layout(&ctx, workspace.get_ref(), vault.get_ref()) else {
        return suggest!();
    };

    match positional(&ctx, "create") {
        0 => offer(&ctx, layout_paths(&layout)),
        1 => offer(&ctx, layout_uuids(&layout)),
        _ => suggest!(),
    }
}

/// Makes a path name an entry
///
/// An entry is at one path, so naming it somewhere else moves it rather than putting it in two
/// places. The entry named need not hold anything yet: what a path names and what an entry holds
/// are written one at a time, and a half-made entry in between is a state a Layout allows.
///
/// # Errors
///
/// Renders [`ErrorLayoutArgument`] when an argument is missing or does not read, and the
/// path-not-allowed, path-already-taken or run-not-in-a-place failures otherwise.
#[command(node = "layout.path.create", entry = EntryLayoutPathCreate)]
pub fn layout_path_create(args: EntryLayoutPathCreate) -> Next {
    let picked = args
        .pick(crate::layout::ARG_LAYOUT)
        .pick_or_route(arg![String], || ErrorLayoutArgument.to_chain())
        .pick_or_route(arg![String], || ErrorLayoutArgument.to_chain())
        .pick(&UNMATCHED)
        .to_result();
    let (layout, path, uuid, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "layout path create") {
        return next;
    }

    StateLayoutPathCreate { path, uuid, layout }.into()
}

/// The state of binding a path.
#[derive(Grouped)]
pub struct StateLayoutPathCreate {
    /// The path to bind.
    path: String,
    /// The entry it is to name.
    uuid: String,
    /// The Layout to work on, when one was named.
    layout: Option<String>,
}

#[chain]
pub fn handle_layout_path_create(
    state: StateLayoutPathCreate,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
) -> Next {
    let StateLayoutPathCreate { path, uuid, layout } = state;

    let path = match path_of(&path) {
        Ok(path) => path,
        Err(next) => return next,
    };
    let layout = match chosen(
        workspace.get_ref(),
        vault.get_ref(),
        layout.as_deref(),
        None,
    ) {
        Ok(layout) => layout,
        Err(next) => return next,
    };
    let id = match uuid_of(&uuid, || {
        layout.entries().into_iter().map(|(id, _)| id).collect()
    }) {
        Ok(id) => id,
        Err(error) => return error.into(),
    };

    if let Err(error) = librorolala::write::layout::create_path(&layout, &path, id) {
        return failed_write(error);
    }

    ResultLayoutContent {
        did: LayoutDid::Bound,
        what: format!("{} -> {id}", path.as_str()),
    }
    .into()
}

#[help(buffer)]
pub fn help_layout_path_remove(_: EntryLayoutPathRemove, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_path.remove_help"),
            "rola layout path"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutPathRemove)]
pub fn desc_layout_path_remove() -> Description {
    t!("cmd_layout_path.remove_description").to_string().into()
}

/// Completes what `rola layout path remove` can be given next.
///
/// The path is one the Layout names, read from the Layout the run would work on.
#[completion(EntryLayoutPathRemove)]
pub fn complete_layout_path_remove(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
) -> Suggest {
    if filling_flag(&ctx, &crate::layout::ARG_LAYOUT) {
        return offer(&ctx, workspace_layout_names(workspace.get_ref()));
    }

    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                crate::layout::ARG_LAYOUT: t!("cmd_layout_path.complete.layout"),
                ARG_SOFT: t!("cmd_layout_path.complete.soft"),
            },
        );
    }

    let Some(layout) = entry_layout(&ctx, workspace.get_ref(), vault.get_ref()) else {
        return suggest!();
    };

    if positional(&ctx, "remove") == 0 {
        offer(&ctx, layout_paths(&layout))
    } else {
        suggest!()
    }
}

/// Makes a path name nothing, or archives it under `@/removed/<date>/`
///
/// What is left is the entry the path named, at no path: a half-made entry, which the Layout
/// allows and `rola layout entries` reports.
///
/// `--soft` moves the path under `@/removed/<date>/` instead, dated in UTC, so the entry stays and
/// reads as deprecated rather than gone. The path it moves to may not already name anything. A path
/// already under `@/removed/` is refused, since archiving it again would nest the marker.
///
/// `--remote` removes the entry the path names from the Vault's own Layout instead: a Vault's
/// entry is a file the Vault holds, and letting one go is the entry going, path and all, rather
/// than the path being unbound. Only the account that holds the entry, or one that administrates
/// the Vault, may remove it, while a soft delete asks only that the Vault's Layout be one the
/// account may write. What the Vault agreed to is written into the copy kept here as well, so the
/// places that read it see the file gone.
///
/// # Errors
///
/// Renders [`ErrorLayoutArgument`] when an argument is missing or does not read, when `--remote` is
/// written beside `--layout`, or when the path is already archived, [`ErrorLayoutMissing`] when the
/// path names nothing, [`ErrorLayoutPathTaken`] when the archive of the day already names something
/// at the target, [`ErrorLayoutHeld`] when another account holds the entry and this one does not
/// administrate the Vault, [`ErrorOffline`] when the Vault's Layout is to be written and the run may
/// not reach it, and the run-not-in-a-place or failed failures otherwise.
#[command(node = "layout.path.remove", entry = EntryLayoutPathRemove)]
pub fn layout_path_remove(args: EntryLayoutPathRemove) -> Next {
    let picked = args
        .pick(crate::layout::ARG_LAYOUT)
        .pick(ARG_REMOTE)
        .pick(ARG_SOFT)
        .pick_or_route(arg![String], || ErrorLayoutArgument.to_chain())
        .pick(&UNMATCHED)
        .to_result();
    let (layout, remote, soft, path, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };
    let remote = matches!(remote, Flag::Active);

    if let Some(next) = crate::unmatched::refused(&unmatched, "layout path remove") {
        return next;
    }

    // Two answers to one question: `--layout` names a Layout and `--remote` names the Vault's own,
    // so a run that wrote both asked for two of them.
    if remote && layout.is_some() {
        return ErrorLayoutArgument.into();
    }

    StateLayoutPathRemove {
        path,
        layout,
        remote,
        soft: matches!(soft, Flag::Active),
    }
    .into()
}

/// The state of unbinding a path.
#[derive(Grouped)]
pub struct StateLayoutPathRemove {
    /// The path to unbind.
    path: String,
    /// The Layout to work on, when one was named.
    layout: Option<String>,
    /// Whether the Vault's own Layout is changed rather than the one being worked in.
    remote: bool,
    /// Whether the path is archived rather than unbound.
    soft: bool,
}

#[chain(routeify)]
pub fn handle_layout_path_remove(
    state: StateLayoutPathRemove,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    current: &mut LazyRes<ResCurrentAccount>,
    offline: &ResOffline,
) -> Next {
    let StateLayoutPathRemove {
        path,
        layout,
        remote: asked,
        soft,
    } = state;

    let path = match path_of(&path) {
        Ok(path) => path,
        Err(next) => return next,
    };

    // An archive of an archive would nest the marker, which nothing reads as where an entry is.
    if soft && !librorolala::write::layout::soft_deletable(&path) {
        return ErrorLayoutArgument.into();
    }

    // A Vault keeps one Layout, and it is the one `--remote` names; it is asked rather than opened
    // here, since the copy kept here is read and never the truth.
    if asked {
        let vault_name = match tracked_vault(workspace.get_ref(), remote.get_ref()) {
            Ok(vault) => vault,
            Err(next) => return next,
        };

        workspace.get_ref().check()?;

        // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run
        // did not fail, so there is a Workspace here to hand on.
        let held = workspace.get_ref().as_ref().unwrap();

        let target = remote.get_ref().vault_or_default(vault_name.clone())?;

        let account_name = current.get_ref().must_bind()?;
        let account = account_named(&account_name, Some(held), None)?;

        // Removing a path in the Vault's own Layout is the only part of this command that leaves
        // the machine, and only `--remote` reaches it: an offline run may not make that removal,
        // and the local unbindings are none of its business.
        if **offline {
            return ErrorOffline.into();
        }

        // A soft delete is a move, so it is the move action that carries it: the Vault is asked to
        // change where the entry is rather than to let it go, which is what lets it need no holder.
        if soft {
            let to = librorolala::write::layout::soft_delete_target(&path);
            let answer = action_move_remote_path(
                held,
                &account,
                target.to_string(),
                path.as_str().to_owned(),
                to.as_str().to_owned(),
            )?;
            let outcome: PathMove = answer.outcome();

            return match outcome {
                PathMove::Moved => {
                    // What the Vault agreed to is written into the copy as well, so a reader here
                    // sees the entry under the marker rather than where it was.
                    if let Err(error) =
                        set_cached_path(held, &vault_name, VAULT_LAYOUT_NAME, &path, &to)
                    {
                        return ErrorLayoutFailed::new(error.to_string()).into();
                    }

                    ResultLayoutContent {
                        did: LayoutDid::Archived,
                        what: format!("{} -> {}", path.as_str(), to.as_str()),
                    }
                    .into()
                }
                PathMove::Missing => ErrorLayoutMissing.into(),
                PathMove::Taken => ErrorLayoutPathTaken.into(),
                PathMove::Malformed => ErrorLayoutArgument.into(),
            };
        }

        let answer = action_remove_remote_path(
            held,
            &account,
            target.to_string(),
            &RemoveRemotePathRequest {
                path: path.as_str().to_owned(),
            },
        )?;
        let outcome: EntryRemove = answer.outcome();

        return match outcome {
            EntryRemove::Removed => {
                // What the Vault agreed to is written into the copy as well, so reading it next
                // does not show an entry the Vault no longer holds.
                if let Err(error) = set_cached_removed(held, &vault_name, VAULT_LAYOUT_NAME, &path)
                {
                    return ErrorLayoutFailed::new(error.to_string()).into();
                }

                ResultLayoutContent {
                    did: LayoutDid::Removed,
                    what: path.as_str().to_owned(),
                }
                .into()
            }
            EntryRemove::Missing => ErrorLayoutMissing.into(),
            EntryRemove::Refused { owner } => ErrorLayoutHeld::new(path.as_str(), owner).into(),
            EntryRemove::Malformed => ErrorLayoutArgument.into(),
        };
    }

    unbind_here(
        workspace.get_ref(),
        vault.get_ref(),
        layout.as_deref(),
        &path,
        soft,
    )
}

/// Unbinds the path in the Layout being worked in, which is what a run without `--remote` does.
///
/// It is [`handle_layout_path_remove`]'s tail, kept apart because the branch that asks the Vault is
/// the longer of the two and neither is the other's to read.
fn unbind_here(
    workspace: &ResWorkspace,
    vault: &ResVault,
    layout: Option<&str>,
    path: &LayoutPath,
    soft: bool,
) -> Next {
    let layout = match chosen(workspace, vault, layout, None) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    if soft {
        let to = librorolala::write::layout::soft_delete_target(path);

        // The day's archive may already hold the path, which is a refusal rather than a second
        // archive under a name nobody would find.
        if layout.id_of(&to).is_some() {
            return ErrorLayoutPathTaken.into();
        }

        if let Err(error) =
            librorolala::write::layout::move_path(&layout, workspace.as_ref(), path, &to)
        {
            return failed_write(error);
        }

        return ResultLayoutContent {
            did: LayoutDid::Archived,
            what: format!("{} -> {}", path.as_str(), to.as_str()),
        }
        .into();
    }

    if let Err(error) = librorolala::write::layout::remove_path(&layout, path) {
        return failed_write(error);
    }

    ResultLayoutContent {
        did: LayoutDid::Unbound,
        what: path.as_str().to_owned(),
    }
    .into()
}

#[help(buffer)]
pub fn help_layout_path_move(_: EntryLayoutPathMove, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_path.move_help"),
            "rola layout path"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutPathMove)]
pub fn desc_layout_path_move() -> Description {
    t!("cmd_layout_path.move_description").to_string().into()
}

/// Completes what `rola layout path move` can be given next.
///
/// Both words are paths the Layout names, so the Layout the run would work on answers both.
#[completion(EntryLayoutPathMove)]
pub fn complete_layout_path_move(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
) -> Suggest {
    if filling_flag(&ctx, &crate::layout::ARG_LAYOUT) {
        return offer(&ctx, workspace_layout_names(workspace.get_ref()));
    }

    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                crate::layout::ARG_LAYOUT: t!("cmd_layout_path.complete.layout"),
            },
        );
    }

    let Some(layout) = entry_layout(&ctx, workspace.get_ref(), vault.get_ref()) else {
        return suggest!();
    };

    if positional(&ctx, "move") < 2 {
        offer(&ctx, layout_paths(&layout))
    } else {
        suggest!()
    }
}

/// The Layout a `layout path` command would work on, from the `--layout` written beside it.
fn entry_layout(
    ctx: &ShellContext,
    workspace: &ResWorkspace,
    vault: &ResVault,
) -> Option<librorolala::layout::Layout> {
    let named = flag_value(ctx, &crate::layout::ARG_LAYOUT);

    chosen_layout(workspace, vault, named.as_deref())
}

/// Moves the entry at one path to another
///
/// `--remote` moves the path in the Vault's own Layout rather than one of the Workspace's: an entry
/// an older run submitted under `@/new/` is located by moving it where it belongs, and deprecating
/// one is moving it under `@/removed/`. A move changes where an entry is rather than who holds it,
/// so any account that may write the Vault's Layout may make one.
///
/// # Errors
///
/// Renders [`ErrorLayoutArgument`] when an argument is missing or does not read, or `--remote` is
/// written beside `--layout`, [`ErrorOffline`] when the Vault's Layout is to be written and the run
/// may not reach it, and the path-not-there or path-already-taken failures otherwise.
#[command(node = "layout.path.move", entry = EntryLayoutPathMove)]
pub fn layout_path_move(args: EntryLayoutPathMove) -> Next {
    let picked = args
        .pick(crate::layout::ARG_LAYOUT)
        .pick(ARG_REMOTE)
        .pick_or_route(arg![String], || ErrorLayoutArgument.to_chain())
        .pick_or_route(arg![String], || ErrorLayoutArgument.to_chain())
        .pick(&UNMATCHED)
        .to_result();
    let (layout, remote, from, to, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };
    let remote = matches!(remote, Flag::Active);

    if let Some(next) = crate::unmatched::refused(&unmatched, "layout path move") {
        return next;
    }

    // Two answers to one question: `--layout` names a Layout and `--remote` names the Vault's own,
    // so a run that wrote both asked for two of them.
    if remote && layout.is_some() {
        return ErrorLayoutArgument.into();
    }

    StateLayoutPathMove {
        from,
        to,
        layout,
        remote,
    }
    .into()
}

/// The state of moving an entry between paths.
#[derive(Grouped)]
pub struct StateLayoutPathMove {
    /// The path it is at.
    from: String,
    /// The path it is to be at.
    to: String,
    /// The Layout to work on, when one was named.
    layout: Option<String>,
    /// Whether the Vault's own Layout is changed rather than the one being worked in.
    remote: bool,
}

#[chain(routeify)]
pub fn handle_layout_path_move(
    state: StateLayoutPathMove,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    current: &mut LazyRes<ResCurrentAccount>,
    offline: &ResOffline,
) -> Next {
    let StateLayoutPathMove {
        from,
        to,
        layout,
        remote: asked,
    } = state;

    let from = match path_of(&from) {
        Ok(path) => path,
        Err(next) => return next,
    };
    let to = match path_of(&to) {
        Ok(path) => path,
        Err(next) => return next,
    };

    // A Vault keeps one Layout, and it is the one `--remote` names; it is moved by asking the
    // Vault rather than by opening anything here, since the copy kept here is read and never
    // written.
    if asked {
        let vault_name = match tracked_vault(workspace.get_ref(), remote.get_ref()) {
            Ok(vault) => vault,
            Err(next) => return next,
        };

        workspace.get_ref().check()?;

        // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run
        // did not fail, so there is a Workspace here to hand on.
        let held = workspace.get_ref().as_ref().unwrap();

        let target = remote.get_ref().vault_or_default(vault_name.clone())?;

        let account_name = current.get_ref().must_bind()?;
        let account = account_named(&account_name, Some(held), None)?;

        // A move in the Vault's own Layout is the only part of this command that leaves the
        // machine, and only `--remote` reaches it: an offline run may not make that move, and the
        // local moves are none of its business.
        if **offline {
            return ErrorOffline.into();
        }

        let answer = action_move_remote_path(
            held,
            &account,
            target.to_string(),
            from.as_str().to_owned(),
            to.as_str().to_owned(),
        )?;
        let outcome: PathMove = answer.outcome();

        return match outcome {
            PathMove::Moved => {
                // What the Vault agreed to is written into the copy as well, so reading it next
                // does not show a path the Vault no longer has.
                if let Err(error) =
                    set_cached_path(held, &vault_name, VAULT_LAYOUT_NAME, &from, &to)
                {
                    return ErrorLayoutFailed::new(error.to_string()).into();
                }

                ResultLayoutContent {
                    did: LayoutDid::Moved,
                    what: format!("{} -> {}", from.as_str(), to.as_str()),
                }
                .into()
            }
            PathMove::Missing => ErrorLayoutMissing.into(),
            PathMove::Taken => ErrorLayoutPathTaken.into(),
            PathMove::Malformed => ErrorLayoutArgument.into(),
        };
    }

    let layout = match chosen(
        workspace.get_ref(),
        vault.get_ref(),
        layout.as_deref(),
        None,
    ) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    if let Err(error) =
        librorolala::write::layout::move_path(&layout, workspace.get_ref().as_ref(), &from, &to)
    {
        return failed_write(error);
    }

    ResultLayoutContent {
        did: LayoutDid::Moved,
        what: format!("{} -> {}", from.as_str(), to.as_str()),
    }
    .into()
}
